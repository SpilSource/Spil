use std::{collections::BTreeSet, sync::Arc, time::Duration};

use axum::{
    extract::{
        State,
        ws::{Message as Frame, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use spil_model::{connector::Connector, id::ConnectorId};
use spil_protocol::{
    Capabilities, Credential, Hello, Message, PROTOCOL_VERSION, Role, StatePath, Welcome,
    methods::{self, SessionHello},
    negotiate,
};
use subtle::ConstantTimeEq;
use tokio::time::timeout;

use super::{AppState, Registry, external, storage_key};

pub(super) async fn upgrade(
    State(hub): State<AppState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Ok(security) = hub.security() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if security.insecure
        || headers.contains_key(header::ORIGIN)
        || headers.contains_key(header::COOKIE)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(code) = security.limit("connectors.hello", 60).await {
        return code.into_response();
    }
    upgrade
        .max_frame_size(256 * 1024)
        .max_message_size(256 * 1024)
        .on_upgrade(move |mut socket| async move {
            let Ok(Some(peer)) = timeout(Duration::from_secs(8), hello(&hub, &mut socket)).await
            else {
                return;
            };
            let Ok(editor) = hub.editor() else { return };
            let registry = editor.connectors.clone();
            drop(hub);
            peer.run(socket, registry).await;
        })
}

fn valid(caps: &Capabilities) -> bool {
    let mut keys = BTreeSet::new();
    let mut actions = BTreeSet::new();
    let mut events = BTreeSet::new();
    let name = |s: &str| s.len() <= 256 && format!("external.{s}").parse::<StatePath>().is_ok();
    caps.surfaces.is_empty()
        && caps.actions.len() <= 256
        && caps.state.len() <= 2048
        && caps.events.len() <= 256
        && caps
            .events
            .iter()
            .all(|e| name(&e.id) && events.insert(&e.id) && e.payload_schema.is_object())
        && caps
            .state
            .iter()
            .all(|field| name(&field.key) && keys.insert(&field.key))
        && caps
            .actions
            .iter()
            .all(|a| name(&a.id) && actions.insert(&a.id) && a.params_schema.is_object())
}

struct Peer {
    last_event: tokio::sync::watch::Sender<Option<String>>,
    welcome: Frame,
    caps: Capabilities,
    session: super::Session,
}

async fn hello(hub: &AppState, socket: &mut WebSocket) -> Option<Peer> {
    let Frame::Text(text) = socket.recv().await?.ok()? else {
        return None;
    };
    let Message::Request(request) = serde_json::from_str(&text).ok()? else {
        return None;
    };
    let Hello {
        role,
        kind,
        protocol_version,
        capabilities,
        credential,
        ..
    } = methods::request_params::<SessionHello>(&request).ok()?;
    let Some(Credential::Bearer { token }) = credential else {
        return None;
    };
    let id = ConnectorId::new(kind).ok()?;
    if role != Role::Connector || !valid(&capabilities) {
        return None;
    }
    let registry = &hub.editor().ok()?.connectors;
    let (key, generation) = {
        let links = registry.lock();
        let link = links.get(&id)?;
        let Connector::External { token, .. } = &link.spec else {
            return None;
        };
        (storage_key(token.secret.as_str()), link.generation)
    };
    let expected = registry.vault.as_ref()?.get(&key).await.ok()??;
    if expected.expose().len() < 32
        || !bool::from(
            token
                .expose()
                .as_bytes()
                .ct_eq(expected.expose().as_bytes()),
        )
    {
        return None;
    }
    let welcome = Welcome {
        negotiated_version: negotiate(PROTOCOL_VERSION, protocol_version).ok()?,
        node_id: id.to_string().into(),
        scopes: vec![],
        hub_id: hub.hub_id.to_string(),
        hub_version: env!("CARGO_PKG_VERSION").into(),
    };
    let response = methods::respond::<SessionHello>(request.id, &welcome).ok()?;
    let frame = Frame::Text(serde_json::to_string(&response).ok()?.into());
    // Reserve without an await. Only the winner sends Welcome, and a failed
    // write follows the same cleanup path as a dropped synchronized socket.
    let mut links = registry.lock();
    let link = links.get_mut(&id)?;
    if link.generation != generation || link.stop.is_some() {
        return None;
    }
    link.generation = registry.changed();
    link.caps = capabilities.clone();
    Some(Peer {
        last_event: link.last_event.clone(),
        welcome: frame,
        caps: capabilities,
        session: link.attach(1),
    })
}

impl Peer {
    async fn run(self, mut socket: WebSocket, registry: Arc<Registry>) {
        let name = self.session.id.to_string();
        self.session
            .run(
                Arc::downgrade(&registry),
                move |actions, state| async move {
                    if matches!(
                        timeout(Duration::from_secs(5), socket.send(self.welcome)).await,
                        Ok(Ok(()))
                    ) {
                        external::serve(socket, name, self.caps, actions, state, self.last_event)
                            .await;
                    }
                },
            )
            .await;
    }
}
