use super::*;

#[tokio::test]
async fn mirror_is_admin_only_and_never_admits_unsigned_bytes() {
    let hub = Server::start(true).await;
    assert_eq!(hub.get("updates", "").await.status(), 401);
    let admin = hub.login().await;
    let state = || async {
        hub.get("updates", &admin)
            .await
            .json::<Value>()
            .await
            .unwrap()
    };
    assert_eq!(state().await["releases"], json!([]));
    let response = hub
        .post("updates/mirror", &admin, json!({}))
        .header("x-spil-release", "e30=")
        .send()
        .await
        .unwrap();
    assert!(response.status().is_client_error());
    assert_eq!(state().await["releases"], json!([]));
    let ids: Value = hub.get("devices", &admin).await.json().await.unwrap();
    assert_eq!(
        hub.post(
            "updates/policy",
            &admin,
            json!({"id":ids[0]["id"],"policy":"auto"})
        )
        .send()
        .await
        .unwrap()
        .status(),
        403
    );
    let http = Server::start(false).await;
    let admin = http.login().await;
    assert_eq!(http.get("updates", &admin).await.status(), 403);
}
