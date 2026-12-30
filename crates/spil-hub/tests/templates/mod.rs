use super::*;

#[tokio::test]
async fn template_routes_require_secure_administration_and_keep_draft_data_out_of_config() {
    let insecure = Server::start(false).await;
    let cookie = insecure.login().await;
    let source = json!({"source":"github:user/repo"});
    assert_eq!(
        insecure
            .post("templates/inspect", &cookie, source.clone())
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let hub = Server::start(true).await;
    assert_eq!(
        hub.post("templates/inspect", "", source)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let admin = hub.login().await;
    super::layout::configure(&hub,&admin,json!({
        "buttons":{"light":{"id":"light","label":"Lamp","actions":[{"connector":"mock","action":"toggle","params":{"key":"lamp"}}]}},
        "pages":{"main":{"id":"main","placements":[{"button":"light","at":{"col":0,"row":0}}]}},
        "profiles":{"desk":{"id":"desk","home":"main"}}
    })).await;
    let view: Value = hub.get("config", &admin).await.json().await.unwrap();
    let export = hub
        .post(
            "templates/export",
            &admin,
            json!({"name":"example","profile":"desk"}),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(export.status(), 200);
    let files: Value = export.json().await.unwrap();
    assert!(files["template.yaml"].as_str().unwrap().contains("example"));
    assert!(
        files["buttons/light.yaml"]
            .as_str()
            .unwrap()
            .contains("toggle")
    );
    let draft = json!({"base":view["revision"],"config":{
        "templates":{"desk":{"source":"github:user/repo","inputs":{}}},
        "template_locks":{"desk":{"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","upstream":{}}}
    }});
    assert_eq!(
        hub.post("config/plan", &admin, draft)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let request = json!({"base":"stale","name":"desk","source":"github:user/repo","commit":"a".repeat(40),"mode":"linked","inputs":{}});
    assert_eq!(
        hub.post("templates/plan", &admin, request.clone())
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        hub.post(
            "templates/apply",
            &admin,
            json!({"request":request,"token":"stale","approved":[]})
        )
        .send()
        .await
        .unwrap()
        .status(),
        409
    );
    let after: Value = hub.get("config", &admin).await.json().await.unwrap();
    assert_eq!(view["revision"], after["revision"]);
}
