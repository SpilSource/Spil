use super::*;
use std::fs;

async fn view(hub: &Server, admin: &str) -> Value {
    hub.get("config", admin)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn editing_the_full_tree_requires_edit_scope_without_device_restrictions() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    for (scopes, profiles, buttons, expected) in [
        (json!(["surface:press"]), json!([]), json!([]), 403),
        (
            json!(["surface:press", "surface:edit"]),
            json!(["studio"]),
            json!([]),
            403,
        ),
        (
            json!(["surface:press", "surface:edit"]),
            json!([]),
            json!(["lamp"]),
            403,
        ),
        (
            json!(["surface:press", "surface:edit"]),
            json!([]),
            json!([]),
            200,
        ),
    ] {
        let window: Value = hub
            .post(
                "pair/open",
                &admin,
                json!({"name":"Tablet","scopes":scopes,"profiles":profiles,"buttons":buttons}),
            )
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let (token, pin) = window["url"]
            .as_str()
            .unwrap()
            .split_once("#pair=")
            .unwrap()
            .1
            .split_once("&fingerprint=")
            .unwrap();
        let cookie = hub.cookies(
            hub.post("pair/browser", "", json!({"token":token,"fingerprint":pin}))
                .send()
                .await
                .unwrap(),
        );
        assert_eq!(hub.get("config", &cookie).await.status(), expected);
        assert_eq!(hub.get("sources", &cookie).await.status(), 403);
        let draft = view(&hub, &admin).await;
        let plan = hub
            .post(
                "config/plan",
                &cookie,
                json!({"base":draft["revision"],"config":{}}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(plan.status(), expected);
    }
}

#[tokio::test]
async fn offline_groups_expose_condition_keys_without_claiming_online_actions() {
    let hub = Server::start(true).await;
    let admin = hub.login().await;
    let catalog = view(&hub, &admin).await;
    assert!(
        catalog["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|key| key["key"] == "pc.os")
    );
    assert!(catalog["actions"].get("pc").is_none());
}

#[tokio::test]
async fn editor_previews_without_writing_then_applies_tests_and_undoes_one_revision() {
    let hub = Server::start(false).await;
    assert_eq!(hub.get("config", "").await.status(), 401);
    let admin = hub.login().await;
    let initial = view(&hub, &admin).await;
    assert_eq!(initial["config"], json!({}));
    assert_eq!(initial["undo"], false);
    let post = |path: &str, data: Value| hub.post(path, &admin, data).send();
    let mut draft = json!({"base":initial["revision"],"config":{
        "buttons":{"light":{"id":"light","label":"Lamp","notes":"desk only","actions":[
          {"connector":"mock","action":"toggle","params":{"key":"lamp"}}
        ]}},
        "pages":{"main":{"id":"main","grid":{"cols":2,"rows":1},"placements":[{"button":"light","at":{"col":0,"row":0}}]}}
    }});
    let plan: Value = post("config/plan", draft.clone())
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(plan["errors"], json!([]));
    assert!(!plan["changes"].as_array().unwrap().is_empty());
    let yaml = hub._dir.path().join("spil.d/buttons/light.yaml");
    assert!(!yaml.exists());
    draft["token"] = plan["token"].clone();
    draft["message"] = json!("Add the desk light");
    let mut changed = draft.clone();
    changed["config"]["buttons"]["light"]["label"] = json!("Changed after preview");
    assert_eq!(post("config/apply", changed).await.unwrap().status(), 409);
    let saved: Value = post("config/apply", draft.clone())
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_ne!(saved["revision"], initial["revision"]);
    assert_eq!(saved["config"], draft["config"]);
    assert_eq!(saved["undo"], true);
    assert!(fs::read_to_string(&yaml).unwrap().contains("desk only"));
    assert_eq!(post("config/apply", draft).await.unwrap().status(), 409);
    assert_eq!(
        post(
            "config/test",
            json!({"base":saved["revision"],"id":"light"})
        )
        .await
        .unwrap()
        .status(),
        204
    );
    let undone: Value = post("config/undo", json!({"base":saved["revision"]}))
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_ne!(undone["revision"], initial["revision"]);
    assert_eq!(undone["config"], initial["config"]);
    assert!(!yaml.exists());
}

#[tokio::test]
async fn file_watch_keeps_the_last_valid_configuration_through_parse_errors() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let dir = hub._dir.path().join("spil.d/buttons");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("desk.yaml");
    fs::write(&path, "id: desk\nlabel: Working\n").unwrap();
    for (label, bad) in [("Working", false), ("Working", true), ("Recovered", false)] {
        if bad {
            fs::write(&path, "id: [").unwrap();
        } else if label == "Recovered" {
            fs::write(&path, "id: desk\nlabel: Recovered\n").unwrap();
        }
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let current = view(&hub, &admin).await;
                if current["error"].is_string() == bad
                    && current["config"]["buttons"]["desk"]["label"] == label
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
    }
}
