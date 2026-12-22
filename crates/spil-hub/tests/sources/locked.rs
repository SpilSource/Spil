use super::*;
use spil_model::asset::{AssetLockEntry, AssetLockFile, MediaType};

#[tokio::test]
async fn locked_url_round_trips_offline_without_disclosing_queries_or_losing_pins() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let root = hub._dir.path().join("spil.d");
    let store = spil_assets::Store::open(&root).unwrap();
    let hash = store.put(SVG.as_bytes()).unwrap();
    let url = "https://cdn.invalid/key.svg?q=private-value";
    let key = format!("url:{url}").parse().unwrap();
    let entry = AssetLockEntry {
        sha256: hash,
        size: SVG.len() as u64,
        media_type: MediaType::Svg,
        fetched_at: None,
        etag: None,
    };
    store
        .save_lock(&AssetLockFile {
            version: 1,
            entries: [(key, entry)].into(),
        })
        .unwrap();
    let list = sources(&hub, &admin).await;
    assert!(!list.to_string().contains("private-value"));
    let request = json!({"source":list["entries"][0]["source"],"kind":"icon","refresh":false});
    let preview = plan(&hub, &admin, &request).await;
    assert_eq!(preview["before"], json!(hash));
    assert_eq!(preview["after"], json!(hash));
    assert_eq!(preview["blocked"], false);
    fs::create_dir(root.join("buttons")).unwrap();
    let different = spil_assets::hash(b"different");
    fs::write(root.join("buttons/url.yaml"),format!(
        "id: logo\nicon: {{ url: 'https://CDN.invalid:443/key.svg?q=private-value', sha256: {different} }}\n"
    )).unwrap();
    let denied = plan(&hub, &admin, &request).await;
    assert_eq!(denied["blocked"], true);
    assert!(!denied.to_string().contains("private-value"));
    assert_eq!(
        hub.post("sources/apply", &admin, request)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert!(
        !sources(&hub, &admin)
            .await
            .to_string()
            .contains("private-value")
    );
    fs::remove_file(root.join("buttons/url.yaml")).unwrap();
    let hex = hash.hex();
    fs::remove_file(root.join("assets/.store/sha256").join(&hex[..2]).join(&hex)).unwrap();
    let missing = plan(
        &hub,
        &admin,
        &json!({"source":url,"kind":"icon","refresh":false}),
    )
    .await;
    assert_eq!(missing["blocked"], true, "{missing}");
}
