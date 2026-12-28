use super::session::Entries;
use spil_connectors::obs;
use spil_protocol::{
    ActionInvoke, ActionPhase, Capabilities, SecretString, StateKeyDecl, StateType, StateValue,
};
use std::{net::SocketAddr, sync::Arc};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone)]
pub(super) struct Local {
    state: watch::Receiver<Option<Arc<Entries>>>,
    send: mpsc::Sender<(ActionInvoke, oneshot::Sender<ActionPhase>)>,
}

impl Local {
    pub(super) fn start(address: SocketAddr, caps: &mut Capabilities) -> Self {
        let password = std::env::var("SPIL_OBS_PASSWORD")
            .ok()
            .map(SecretString::new);
        caps.actions.extend(obs::actions());
        caps.state.extend(obs::keys());
        caps.state.push(StateKeyDecl {
            key: "obs.online".into(),
            title: Some("OBS connected".into()),
            ty: StateType::Bool,
        });
        let (send, actions) = mpsc::channel(4);
        let (publisher, state) = watch::channel(None);
        tokio::spawn(obs::run(address, password, actions, publisher));
        Self { state, send }
    }

    pub(super) fn extend(&self, entries: &mut Entries) {
        let state = self.state.borrow();
        entries.insert(
            "obs.online".into(),
            StateValue::Known(state.is_some().into()),
        );
        for field in obs::keys() {
            let value = state
                .as_ref()
                .and_then(|values| values.get(&field.key))
                .cloned()
                .filter(|value| {
                    serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() <= 20 * 1024)
                })
                .unwrap_or(StateValue::Unknown);
            entries.insert(field.key, value);
        }
    }
    pub(super) async fn execute(&self, action: ActionInvoke) -> ActionPhase {
        let (tx, rx) = oneshot::channel();
        if self.state.borrow().is_some()
            && self.send.try_send((action, tx)).is_ok()
            && let Ok(result) = rx.await
        {
            return result;
        }
        ActionPhase::Failed {
            reason: "OBS unavailable".into(),
        }
    }
}
