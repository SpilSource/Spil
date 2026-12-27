use std::{collections::BTreeMap, sync::Arc};

use axum::http::StatusCode;
use serde_json::Value;
use spil_model::{
    button::{ActionStep, Button, Invoke},
    config::Config,
};
use spil_protocol::{ActionInvoke, ActionPhase, StatePath, StateSnapshot, StateValue};

use super::navigation;
use crate::{AppState, deck::Deck, security::HttpResult};

#[derive(Clone, Default, PartialEq)]
pub(super) struct Snapshot {
    pub values: BTreeMap<StatePath, StateValue>,
    groups: BTreeMap<String, (Arc<StateSnapshot>, u64)>,
}

fn mock_index(call: &Invoke) -> Option<usize> {
    if call.action != "toggle" || call.params.len() != 1 {
        return None;
    }
    Deck::index(call.params.get("key")?.as_str()?)
}

impl Snapshot {
    pub(super) async fn capture(hub: &AppState, config: &Config, studio: &StateSnapshot) -> Self {
        let groups = match &hub.pc {
            Some(pc) => pc.groups(config).await,
            None => BTreeMap::new(),
        };
        let mut values = BTreeMap::new();
        for snapshot in
            std::iter::once(studio).chain(groups.values().map(|(snap, _)| snap.as_ref()))
        {
            for (name, value) in &snapshot.entries {
                if let Ok(key) = format!("{}.{name}", snapshot.stream.as_str()).parse() {
                    values.insert(key, value.clone());
                }
            }
        }
        navigation::normalize(config, &mut values);
        Self { values, groups }
    }

    fn supports(&self, call: &Invoke) -> bool {
        if call.connector.as_str() == "mock" {
            return mock_index(call).is_some();
        }
        let Some((state, _)) = self.groups.get(call.connector.as_str()) else {
            return false;
        };
        let Some(StateValue::Known(Value::Array(actions))) = state.entries.get("actions") else {
            return false;
        };
        actions.iter().any(|a| a.as_str() == Some(&call.action))
    }

    pub(super) fn steps<'a>(&self, button: &'a Button) -> Option<&'a [ActionStep]> {
        if button
            .available_when
            .as_ref()
            .is_some_and(|c| !c.evaluate(&self.values).is_active())
        {
            return None;
        }
        let steps = button
            .variants
            .iter()
            .find(|v| v.when.evaluate(&self.values).is_active())
            .map_or(&button.actions, |v| &v.actions);
        (!steps.is_empty()
            && steps.iter().all(|step| match step {
                ActionStep::Invoke(call) => self.supports(call),
                _ => true,
            }))
        .then_some(steps)
    }

    pub(super) async fn invoke(
        &self,
        hub: &AppState,
        config: &Config,
        call: &Invoke,
    ) -> HttpResult<()> {
        const OFFLINE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
        let id = call.connector.as_str();
        if id == "mock" {
            let index = mock_index(call).ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            return hub.toggle(index).await.then_some(()).ok_or(OFFLINE);
        }
        let pc = hub.pc.as_ref().ok_or(OFFLINE)?;
        let (snapshot, selection) = self.groups.get(id).ok_or(OFFLINE)?;
        let Some(StateValue::Known(Value::String(machine))) = snapshot.entries.get("machine")
        else {
            return Err(OFFLINE);
        };
        let action = ActionInvoke {
            invocation: uuid::Uuid::new_v4().to_string().into(),
            action: call.action.clone(),
            params: Value::Object(call.params.clone().into_iter().collect()),
        };
        if pc
            .invoke_group(id, config, machine, *selection, action)
            .await?
            != ActionPhase::Done
        {
            return Err(StatusCode::BAD_GATEWAY);
        }
        Ok(())
    }
}
