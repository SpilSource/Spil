//! A process-local counter. See docs/connector-sdk.md for setup and a deck button.

use std::{collections::BTreeMap, env, sync::Arc};

use anyhow::{Context, Result};
use serde_json::json;
use spil_connector_sdk::{ActionRequest, ChannelConnector, Client};
use spil_protocol::{
    ActionDecl, ActionPhase, Capabilities, CatalogInfo, SecretString, SideEffect, StateKeyDecl,
    StateType, StateValue,
};
use tokio::sync::{mpsc, watch};

fn state(count: u32) -> Arc<BTreeMap<String, StateValue>> {
    Arc::new(BTreeMap::from([(
        "count".into(),
        StateValue::Known(json!(count)),
    )]))
}

fn counter() -> ChannelConnector {
    let capabilities = Capabilities {
        actions: vec![ActionDecl {
            id: "increment".into(),
            title: "Increment counter".into(),
            description: Some("Add one to this connector's counter".into()),
            params_schema: json!({"type":"object", "properties":{}, "additionalProperties":false}),
            side_effect: SideEffect::Local,
        }],
        state: vec![StateKeyDecl {
            key: "count".into(),
            title: Some("Count".into()),
            ty: StateType::Number {
                unit: None,
                min: Some(0.0),
                max: Some(f64::from(u32::MAX)),
            },
        }],
        catalog: Some(CatalogInfo {
            searchable: true,
            total: Some(2),
        }),
        ..Capabilities::default()
    };
    let (actions, mut calls) = mpsc::channel::<ActionRequest>(8);
    let (updates, current) = watch::channel(Some(state(0)));
    tokio::spawn(async move {
        let mut count = 0_u32;
        while let Some((action, reply)) = calls.recv().await {
            if reply.is_closed() {
                continue;
            }
            let phase = if action.action != "increment" || action.params != json!({}) {
                ActionPhase::Failed {
                    reason: "expected increment with empty params".into(),
                }
            } else if let Some(next) = count.checked_add(1) {
                count = next;
                updates.send_replace(Some(state(count)));
                ActionPhase::Done
            } else {
                ActionPhase::Failed {
                    reason: "counter full".into(),
                }
            };
            let _ = reply.send(phase);
        }
    });
    ChannelConnector::new("counter", capabilities, actions, current)
}

#[tokio::main]
async fn main() -> Result<()> {
    let endpoint = env::var("SPIL_CONNECTOR_URL").context("set SPIL_CONNECTOR_URL")?;
    let pin = env::var("SPIL_CONNECTOR_PIN").ok();
    let token = env::var("SPIL_CONNECTOR_TOKEN")
        .ok()
        .context("set SPIL_CONNECTOR_TOKEN")?;
    let client = Client::new(&endpoint, pin.as_deref(), SecretString::new(token))?;
    let connector = counter();
    eprintln!("Starting counter; press Ctrl-C to stop");
    tokio::select! {
        result = client.run(&connector) => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spil_connector_sdk::Connector;
    use spil_protocol::ActionInvoke;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn increments_only_for_the_declared_action_and_valid_params() {
        let worker = counter();
        let state = worker.state();
        assert_eq!(worker.capabilities().actions.len(), 1);
        assert_eq!(worker.capabilities().actions[0].id, "increment");
        assert_eq!(
            state.borrow().as_ref().unwrap()["count"],
            StateValue::Known(json!(0))
        );
        for (i, (action, params, accepted, count)) in [
            ("increment", json!({}), true, 1),
            ("reset", json!({}), false, 1),
            ("increment", json!({"by":5}), false, 1),
            ("increment", json!({}), true, 2),
        ]
        .into_iter()
        .enumerate()
        {
            let (send, reply) = oneshot::channel();
            let invoke = ActionInvoke {
                invocation: i.to_string().into(),
                action: action.into(),
                params,
            };
            worker.actions().try_send((invoke, send)).unwrap();
            let phase = reply.await.unwrap();
            assert!(phase.is_terminal());
            assert_eq!(phase == ActionPhase::Done, accepted);
            assert_eq!(
                state.borrow().as_ref().unwrap()["count"],
                StateValue::Known(json!(count))
            );
        }
    }
}
