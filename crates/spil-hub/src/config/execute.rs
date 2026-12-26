use std::{collections::BTreeMap, time::Duration};

use axum::http::StatusCode;
use serde_json::Value;
use spil_model::button::{ActionStep, Button};
use spil_protocol::{ActionInvoke, ActionPhase, StatePath, StateSnapshot, StateValue};

use crate::{AppState, deck::Deck, security::HttpResult};

fn project(values: &mut BTreeMap<StatePath, StateValue>, snapshot: &StateSnapshot) {
    for (name, value) in &snapshot.entries {
        if let Ok(key) = format!("{}.{name}", snapshot.stream.as_str()).parse() {
            values.insert(key, value.clone());
        }
    }
}

pub(super) async fn run(hub: &AppState, revision: &str, button: &Button) -> HttpResult<()> {
    const OFFLINE: StatusCode = StatusCode::SERVICE_UNAVAILABLE;
    const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
    let mut values = BTreeMap::new();
    project(&mut values, &hub.subscribe().await.ok_or(OFFLINE)?.snapshot);
    let mut target = None;
    if let Some(pc) = &hub.pc {
        let (snapshot, selection) = pc.selected().await;
        project(&mut values, &snapshot);
        if let Some(StateValue::Known(Value::String(machine))) = snapshot.entries.get("machine") {
            target = Some((pc, machine.clone(), selection));
        }
    }
    if button
        .available_when
        .as_ref()
        .is_some_and(|c| !c.evaluate(&values).is_active())
    {
        return Err(StatusCode::CONFLICT);
    }
    let steps = button
        .variants
        .iter()
        .find(|v| v.when.evaluate(&values).is_active())
        .map_or(&button.actions, |v| &v.actions);
    if steps.is_empty() {
        return Err(INVALID);
    }
    for step in steps {
        if hub.editor()?.active.borrow().id != revision {
            return Err(StatusCode::CONFLICT);
        }
        match step {
            ActionStep::Delay { delay_ms } => {
                tokio::time::sleep(Duration::from_millis((*delay_ms).into())).await
            }
            ActionStep::Invoke(call) => match call.connector.as_str() {
                "mock" if call.action == "toggle" && call.params.len() == 1 => {
                    let index = call
                        .params
                        .get("key")
                        .and_then(Value::as_str)
                        .and_then(Deck::index)
                        .ok_or(INVALID)?;
                    if !hub.toggle(index).await {
                        return Err(OFFLINE);
                    }
                }
                "pc" => {
                    let (pc, machine, selection) = target.as_ref().ok_or(OFFLINE)?;
                    let action = ActionInvoke {
                        invocation: uuid::Uuid::new_v4().to_string().into(),
                        action: call.action.clone(),
                        params: Value::Object(call.params.clone().into_iter().collect()),
                    };
                    if pc.invoke(machine, *selection, action).await? != ActionPhase::Done {
                        return Err(StatusCode::BAD_GATEWAY);
                    }
                }
                _ => return Err(INVALID),
            },
            // A test press has no surface whose navigation it may mutate.
            ActionStep::Navigate { .. } | ActionStep::Home | ActionStep::Back => {
                return Err(INVALID);
            }
        }
    }
    Ok(())
}
