//! Connector ownership follows the reviewed configuration. A replacement gets a
//! new generation even if the same endpoint immediately reconnects.
mod admin;
mod external;
mod socket;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::http::StatusCode;
use spil_connector_sdk::{
    ActionRequest as Request, ChannelConnector, Connector as Worker, StateReceiver,
};
use spil_connectors::{webhook, wol};
use spil_model::{config::Config, connector::Connector, id::ConnectorId};
use spil_protocol::{ActionInvoke, ActionPhase, Capabilities, StatePath, StateValue};
use spil_vault::Vault;
use tokio::sync::{mpsc, oneshot, watch};

use crate::{AppState, security::HttpResult};
pub(crate) use admin::{export, routes};

type Entries = BTreeMap<String, StateValue>;
type Live = Option<Arc<Entries>>;
const OFFLINE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

fn storage_key(name: &str) -> String {
    format!("connector:{name}")
}

struct Link {
    spec: Connector,
    generation: u64,
    caps: Capabilities,
    state: Live,
    worker: Option<Box<dyn Worker>>,
    last_event: watch::Sender<Option<String>>,
    stop: Option<oneshot::Sender<()>>,
    paths: BTreeSet<StatePath>,
}

impl Link {
    fn new(spec: Connector, generation: u64) -> Self {
        let mut caps = Capabilities::default();
        let mut state = Some(Arc::new(Entries::new()));
        match &spec {
            Connector::Webhook { .. } => caps.actions.push(webhook::action()),
            Connector::WakeOnLan { .. } => caps.actions.push(wol::action()),
            Connector::HomeAssistant { .. } => {
                state = None;
                caps.actions = spil_connectors::ha::actions();
            }
            Connector::External { .. } => state = None,
        }
        Self {
            spec,
            generation,
            caps,
            state,
            worker: None,
            last_event: watch::Sender::new(None),
            stop: None,
            paths: BTreeSet::new(),
        }
    }

    fn attach(&mut self, capacity: usize) -> Session {
        let (send, requests) = mpsc::channel(capacity);
        let (state, updates) = watch::channel(None);
        let (cancel, stop) = oneshot::channel();
        let id = self.spec.id().clone();
        self.worker = Some(Box::new(ChannelConnector::new(
            id.to_string(),
            self.caps.clone(),
            send,
            updates,
        )));
        self.stop = Some(cancel);
        Session {
            id,
            generation: self.generation,
            requests,
            state,
            stop,
        }
    }

    fn uses(&self, name: &str) -> bool {
        match &self.spec {
            Connector::External { token, .. } | Connector::HomeAssistant { token, .. } => {
                token.secret.as_str() == name
            }
            Connector::Webhook { secrets, .. } => secrets.iter().any(|r| r.secret.as_str() == name),
            Connector::WakeOnLan { .. } => false,
        }
    }
}

struct Session {
    id: ConnectorId,
    generation: u64,
    requests: mpsc::Receiver<Request>,
    state: watch::Sender<Live>,
    stop: oneshot::Receiver<()>,
}

impl Session {
    async fn run<F: Future<Output = ()>>(
        self,
        registry: std::sync::Weak<Registry>,
        start: impl FnOnce(mpsc::Receiver<Request>, watch::Sender<Live>) -> F,
    ) {
        let Self {
            id,
            mut generation,
            requests,
            state,
            mut stop,
        } = self;
        let Some(mut updates) = registry.upgrade().and_then(|r| r.receiver(&id, generation)) else {
            return;
        };
        let transport = start(requests, state);
        tokio::pin!(transport);
        loop {
            tokio::select! {
                biased;
                _=&mut stop=>return,
                result=updates.changed()=>if result.is_err(){break},
                _=&mut transport=>break,
            }
            let Some(registry) = registry.upgrade() else {
                return;
            };
            let mut links = registry.lock();
            let Some(link) = links.get_mut(&id).filter(|l| l.generation == generation) else {
                return;
            };
            let next = updates.borrow_and_update().clone();
            let online = next.is_some() != link.state.is_some();
            if online
                || link.paths.iter().any(|path| {
                    let old = link
                        .state
                        .as_ref()
                        .and_then(|values| values.get(path.key()));
                    let new = next.as_ref().and_then(|values| values.get(path.key()));
                    old != new
                })
            {
                let epoch = registry.changed();
                if online {
                    link.generation = epoch;
                    generation = epoch;
                }
            }
            link.state = next;
        }
        let Some(registry) = registry.upgrade() else {
            return;
        };
        let mut links = registry.lock();
        if let Some(link) = links.get_mut(&id).filter(|l| l.generation == generation) {
            link.worker = None;
            link.last_event.send_replace(None);
            link.stop = None;
            link.state = None;
            link.generation = registry.changed();
        }
    }
}

type Links = BTreeMap<ConnectorId, Link>;

pub(crate) struct Registry {
    vault: Option<Vault>,
    links: Mutex<Links>,
    changes: watch::Sender<u64>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Default)]
pub(crate) struct Routes(BTreeMap<String, (u64, BTreeSet<String>)>);

impl Routes {
    pub(crate) fn supports(&self, id: &str, action: &str) -> bool {
        self.0
            .get(id)
            .is_some_and(|(_, actions)| actions.contains(action))
    }

    pub(crate) async fn invoke(
        &self,
        hub: &AppState,
        id: &ConnectorId,
        action: ActionInvoke,
    ) -> HttpResult<()> {
        let (generation, actions) = self.0.get(id.as_str()).ok_or(OFFLINE)?;
        if !actions.contains(&action.action) {
            return Err(INVALID);
        }
        let registry = &hub.config.as_ref().ok_or(OFFLINE)?.connectors;
        let result = tokio::time::timeout(
            Duration::from_secs(35),
            registry.execute(id, *generation, &action),
        )
        .await
        .unwrap_or(Err(StatusCode::GATEWAY_TIMEOUT));
        let phase = if result.is_ok() {
            ActionPhase::Done
        } else {
            ActionPhase::Failed {
                reason: "connector failed".into(),
            }
        };
        let terminal = crate::state::event(&action, phase);
        hub.store
            .record(&action, &terminal, None)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        result
    }
}

impl Registry {
    fn start_ha(self: &Arc<Self>, link: &mut Link, vault: Vault, url: String, key: String) {
        let session = link.attach(16);
        tokio::spawn(
            session.run(Arc::downgrade(self), move |requests, state| async move {
                if let Ok(Some(token)) = vault.get(&key).await {
                    spil_connectors::ha::run(url, token, requests, state).await;
                }
            }),
        );
    }

    fn receiver(&self, id: &ConnectorId, generation: u64) -> Option<StateReceiver> {
        let links = self.lock();
        let link = links.get(id).filter(|l| l.generation == generation)?;
        Some(link.worker.as_ref()?.state())
    }

    pub(crate) fn new(hub: &AppState) -> Arc<Self> {
        Arc::new(Self {
            vault: hub
                .security
                .as_ref()
                .filter(|s| !s.insecure)
                .map(|s| s.vault().clone()),
            links: Mutex::default(),
            changes: watch::Sender::new(0),
        })
    }
    fn lock(&self) -> MutexGuard<'_, Links> {
        self.links.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn changed(&self) -> u64 {
        self.changes.send_modify(|n| *n += 1);
        *self.changes.borrow()
    }
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }
    pub(crate) fn configure(self: &Arc<Self>, config: &Config, rotated: Option<&str>) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let mut paths = referenced_paths(config);
        let mut links = self.lock();
        links.retain(|id, link| {
            config.connectors.get(id) == Some(&link.spec)
                && !rotated.is_some_and(|key| link.uses(key))
        });
        let generation = self.changed();
        for (id, spec) in &config.connectors {
            let referenced = paths.remove(id.as_str()).unwrap_or_default();
            if let Some(link) = links.get_mut(id) {
                link.paths = referenced;
                continue;
            }
            let mut link = Link::new(spec.clone(), generation);
            link.paths = referenced;
            if let Connector::HomeAssistant { url, token, .. } = spec {
                self.start_ha(
                    &mut link,
                    vault.clone(),
                    url.clone(),
                    storage_key(token.secret.as_str()),
                );
            }
            links.insert(id.clone(), link);
        }
    }

    pub(crate) fn snapshot(
        &self,
        config: &Config,
        values: &mut BTreeMap<StatePath, StateValue>,
    ) -> Routes {
        let mut routes = Routes::default();
        for (id, link) in self.lock().iter() {
            if config.connectors.get(id) != Some(&link.spec) {
                continue;
            }
            let Some(state) = &link.state else { continue };
            routes.0.insert(
                id.to_string(),
                (
                    link.generation,
                    link.caps.actions.iter().map(|a| a.id.clone()).collect(),
                ),
            );
            for path in &link.paths {
                if let Some(value) = state.get(path.key()) {
                    values.insert(path.clone(), value.clone());
                }
            }
        }
        routes
    }

    async fn execute(
        &self,
        id: &ConnectorId,
        generation: u64,
        action: &ActionInvoke,
    ) -> HttpResult<()> {
        let (spec, pending) = {
            let links = self.lock();
            let link = links
                .get(id)
                .filter(|l| l.generation == generation && l.state.is_some())
                .ok_or(OFFLINE)?;
            let pending = if let Some(worker) = &link.worker {
                let (tx, rx) = oneshot::channel();
                worker
                    .actions()
                    .try_send((action.clone(), tx))
                    .map_err(|_| StatusCode::CONFLICT)?;
                Some(rx)
            } else {
                None
            };
            (link.spec.clone(), pending)
        };
        let params = &action.params;
        match spec {
            Connector::Webhook { url, secrets, .. } => {
                let mut resolved = BTreeMap::new();
                for name in webhook::references(params).map_err(|_| INVALID)? {
                    if !secrets.iter().any(|r| r.secret.as_str() == name) {
                        return Err(StatusCode::FORBIDDEN);
                    }
                    let secret = self
                        .vault
                        .as_ref()
                        .ok_or(OFFLINE)?
                        .get(&storage_key(&name))
                        .await
                        .map_err(|_| OFFLINE)?
                        .ok_or(OFFLINE)?;
                    resolved.insert(name, secret);
                }
                if !self
                    .lock()
                    .get(id)
                    .is_some_and(|l| l.generation == generation)
                {
                    return Err(OFFLINE);
                }
                webhook::send(&url, params, &resolved)
                    .await
                    .map_err(|_| StatusCode::BAD_GATEWAY)
            }
            Connector::WakeOnLan { members, .. } => {
                let object = params.as_object().filter(|o| o.len() == 1).ok_or(INVALID)?;
                let member = object
                    .get("member")
                    .and_then(|v| v.as_str())
                    .ok_or(INVALID)?;
                let target = members.get(member).ok_or(INVALID)?;
                wol::wake(
                    &target.mac,
                    target.destination.parse().map_err(|_| INVALID)?,
                )
                .await
                .map_err(|_| StatusCode::BAD_GATEWAY)
            }
            _ => match pending.ok_or(OFFLINE)?.await {
                Ok(ActionPhase::Done) => Ok(()),
                _ => Err(StatusCode::BAD_GATEWAY),
            },
        }
    }
}

// Project only keys referenced by conditions and readouts, including inactive
// overrides. A 20,000-entity HA snapshot must not be copied per tap or timer.
fn referenced_paths(config: &Config) -> BTreeMap<String, BTreeSet<StatePath>> {
    let mut paths = BTreeMap::<String, BTreeSet<StatePath>>::new();
    for path in config.state_paths() {
        paths
            .entry(path.source().to_owned())
            .or_default()
            .insert(path.clone());
    }
    paths
}
