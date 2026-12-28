use std::{collections::BTreeMap, sync::Arc};

use serde_json::json;
use spil_connector_sdk::{ChannelConnector, Connector, catalog_search};
use spil_protocol::{
    ActionDecl, ActionInvoke, ActionPhase, Capabilities, CatalogKind, CatalogQuery, SideEffect,
    StateKeyDecl, StateType, StateValue,
};
use tokio::sync::{mpsc, oneshot, watch};

fn catalog() -> Capabilities {
    Capabilities {
        actions: vec![ActionDecl {
            id: "turn_on".into(),
            title: "Light up".into(),
            params_schema: json!({"type": "object"}),
            description: None,
            side_effect: SideEffect::Network,
        }],
        state: (0..205)
            .map(|i| StateKeyDecl {
                key: format!("sensor.{i}"),
                title: (i % 2 == 0).then(|| format!("Light {i}")),
                ty: StateType::Bool,
            })
            .collect(),
        ..Capabilities::default()
    }
}

fn query() -> CatalogQuery {
    CatalogQuery {
        query: "LIGHT".into(),
        kind: CatalogKind::State,
        cursor: None,
        limit: 100,
    }
}

#[test]
fn search_by_title_or_id_pages_only_matches_in_declaration_order() {
    let caps = catalog();
    let mut q = query();
    let first = catalog_search(&caps, &q).unwrap();
    assert_eq!(first.state.len(), 100);
    assert!(first.actions.is_empty());
    q.cursor = Some(first.next_cursor.unwrap());
    let last = catalog_search(&caps, &q).unwrap();
    assert_eq!(
        last.state,
        caps.state[200..]
            .iter()
            .step_by(2)
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_eq!(last.next_cursor, None);
    q.cursor = None;
    q.query = "SENSOR.111".into();
    assert_eq!(
        catalog_search(&caps, &q).unwrap().state,
        caps.state[111..112]
    );
    q.kind = CatalogKind::Actions;
    for text in ["turn", "Light", ""] {
        q.query = text.into();
        let page = catalog_search(&caps, &q).unwrap();
        assert_eq!(page.actions, caps.actions);
        assert!(page.state.is_empty());
    }
}

#[test]
fn rejects_excessive_or_invalid_queries() {
    for q in [
        CatalogQuery {
            limit: 0,
            ..query()
        },
        CatalogQuery {
            limit: 101,
            ..query()
        },
        CatalogQuery {
            query: "a".repeat(257),
            ..query()
        },
        CatalogQuery {
            cursor: Some("-1".into()),
            ..query()
        },
        CatalogQuery {
            cursor: Some("999999999999999999999".into()),
            ..query()
        },
        CatalogQuery {
            cursor: Some("104".into()),
            ..query()
        },
    ] {
        assert!(catalog_search(&catalog(), &q).is_err(), "{q:?}");
    }
}

#[tokio::test]
async fn trait_object_preserves_live_state_and_action_channels() {
    let (tx, mut rx) = mpsc::channel(1);
    let (updates, state) = watch::channel(None);
    let connector: Arc<dyn Connector> =
        Arc::new(ChannelConnector::new("desk", catalog(), tx, state));
    assert_eq!(connector.id(), "desk");
    assert_eq!(connector.capabilities(), catalog());
    assert_eq!(connector.search(&query()).unwrap().state.len(), 100);
    let mut stream = connector.state();
    assert!(stream.borrow().is_none());
    let entries = Arc::new(BTreeMap::from([(
        "sensor.1".into(),
        StateValue::Known(json!(false)),
    )]));
    updates.send(Some(entries.clone())).unwrap();
    stream.changed().await.unwrap();
    assert_eq!(stream.borrow().as_ref(), Some(&entries));
    let (reply, result) = oneshot::channel();
    let invoke = ActionInvoke {
        invocation: "i".into(),
        action: "turn_on".into(),
        params: json!({}),
    };
    connector
        .actions()
        .try_send((invoke.clone(), reply))
        .unwrap();
    let (received, send) = rx.try_recv().unwrap();
    assert_eq!(received, invoke);
    send.send(ActionPhase::Done).unwrap();
    assert_eq!(result.await.unwrap(), ActionPhase::Done);
}
