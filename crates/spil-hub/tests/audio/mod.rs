use super::*;

pub(super) fn wav() -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(1636u32.to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend(1600u32.to_le_bytes());
    bytes.resize(1644, 0);
    bytes
}

#[tokio::test]
async fn imported_board_verifies_media_before_advertising_it() {
    let repo = tempfile::tempdir().unwrap();
    let store = spil_assets::Store::open(repo.path()).unwrap();
    let sound = store.put(&wav()).unwrap();
    let board = |sound| {
        json!({"settings":{"monitor":1,"mic":1,"duck":false},
        "pads":[{"id":"bell","label":"Doorbell","sound":sound,"route":"both","monitor":1,"mic":1}]})
    };
    let path = repo.path().join("soundboard.json");
    let hub = AppState::open(":memory:").await.unwrap();
    std::fs::write(&path, board(sound).to_string()).unwrap();
    assert!(hub.clone().with_assets(repo.path()).is_ok());
    std::fs::write(&path, board(store.put(b"not audio").unwrap()).to_string()).unwrap();
    assert!(hub.clone().with_assets(repo.path()).is_err());
    std::fs::write(&path, board(sound).to_string()).unwrap();
    let hex = sound.hex();
    std::fs::write(
        repo.path()
            .join("assets/.store/sha256")
            .join(&hex[..2])
            .join(&hex),
        b"bad hash",
    )
    .unwrap();
    assert!(hub.with_assets(repo.path()).is_err());
}

#[tokio::test]
async fn live_segments_are_ordered_ephemeral_and_scoped_to_the_published_pad() {
    let hub = Server::start(false).await;
    let admin = hub.login().await;
    let publish = |sequence: u64, bytes: Vec<u8>| {
        hub.client
            .post(format!("{}/api/audio/live/bell/{sequence}", hub.origin))
            .header("origin", &hub.origin)
            .header("cookie", &admin)
            .header("x-spil-csrf", "1")
            .body(bytes)
            .send()
    };
    assert_eq!(publish(1, wav()).await.unwrap().status(), 404);
    let hash: String = hub
        .client
        .post(format!("{}/api/assets/sound", hub.origin))
        .header("origin", &hub.origin)
        .header("cookie", &admin)
        .header("x-spil-csrf", "1")
        .body(wav())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pad = json!({"id":"bell","label":"Doorbell","sound":hash,"route":"monitor","monitor":0.5,"mic":0.7});
    assert_eq!(
        hub.post("audio/pad", &admin, pad)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    let segment = |seq: u8| {
        let mut data = wav();
        data[44] = seq;
        data
    };
    assert_eq!(publish(1, segment(1)).await.unwrap().status(), 204);
    assert_eq!(publish(1, segment(1)).await.unwrap().status(), 409);
    assert_eq!(publish(3, segment(3)).await.unwrap().status(), 409);
    assert_eq!(publish(2, segment(2)).await.unwrap().status(), 204);
    assert_eq!(hub.get("audio/live/bell", "").await.status(), 401);
    let list: Value = hub
        .get("audio/live/bell", &admin)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(list[0]["sequence"], 1);
    assert_eq!(list[1]["sequence"], 2);
    let hex = &list[1]["sound"].as_str().unwrap()[7..];
    let url = format!("{}/assets/sha256/{hex}", hub.origin);
    let response = hub
        .client
        .get(&url)
        .header("cookie", &admin)
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.bytes().await.unwrap().as_ref(), segment(2));
    assert!(
        !hub._dir
            .path()
            .join("spil.d/assets/.store/sha256")
            .join(&hex[..2])
            .join(hex)
            .exists()
    );
    for seq in 3..=10 {
        assert_eq!(
            publish(seq.into(), segment(seq)).await.unwrap().status(),
            204
        );
    }
    let window: Vec<Value> = hub
        .get("audio/live/bell", &admin)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(window.len(), 8);
    assert_eq!(window[0]["sequence"], 3);
    assert_eq!(
        hub.client
            .get(&url)
            .header("cookie", &admin)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        hub.post("audio/live/bell/stop", &admin, json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        hub.client
            .get(&url)
            .header("cookie", &admin)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert_eq!(publish(1, segment(2)).await.unwrap().status(), 204);
    let other = hub.login().await;
    assert!(
        hub.post("logout", &admin, json!({}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(
        hub.client
            .get(&url)
            .header("cookie", &other)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let admin = other;
    assert_eq!(
        hub.client
            .post(format!("{}/api/audio/live/bell/1", hub.origin))
            .header("origin", &hub.origin)
            .header("cookie", &admin)
            .header("x-spil-csrf", "1")
            .body(segment(2))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        hub.post("audio/remove", &admin, json!({"id":"bell"}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        hub.client
            .get(url)
            .header("cookie", &admin)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test]
async fn immutable_media_is_bound_to_the_authorized_pad_and_supports_ranges() {
    let hub = Server::start(false).await;
    assert_eq!(hub.get("audio", "").await.status(), 401);
    let admin = hub.login().await;
    let upload = |kind: &str, bytes: Vec<u8>| {
        hub.client
            .post(format!("{}/api/assets/{kind}", hub.origin))
            .header("origin", &hub.origin)
            .header("cookie", &admin)
            .header("x-spil-csrf", "1")
            .body(bytes)
            .send()
    };
    assert_eq!(
        upload("sound", b"<html>".to_vec()).await.unwrap().status(),
        422
    );
    let sound: String = upload("sound", wav())
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let icon:String=upload("icon",br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#.to_vec()).await.unwrap().error_for_status().unwrap().json().await.unwrap();
    let asset = |hash: &str| format!("{}/assets/sha256/{}", hub.origin, &hash[7..]);
    let request = |cookie: &str| hub.client.get(asset(&sound)).header("cookie", cookie);
    let fetch = request(&admin)
        .header("range", "bytes=4-11")
        .send()
        .await
        .unwrap();
    assert_eq!(fetch.status(), 206);
    assert_eq!(fetch.headers()["content-range"], "bytes 4-11/1644");
    assert_eq!(fetch.headers()["content-type"], "audio/wav");
    assert_eq!(
        fetch.headers()["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    assert!(
        fetch.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert_eq!(fetch.bytes().await.unwrap().as_ref(), &wav()[4..12]);
    for (range, status, expected) in [
        ("bytes=-4", 206, 4),
        ("bytes=1600-", 206, 44),
        ("bytes=1643-9600", 206, 1),
        ("bytes=-0", 416, 0),
        ("bytes=4-2", 416, 0),
        ("bytes=0-1,4-5", 416, 0),
    ] {
        let response = request(&admin).header("range", range).send().await.unwrap();
        assert_eq!(response.status(), status, "{range}");
        assert_eq!(response.bytes().await.unwrap().len(), expected, "{range}");
    }
    assert_eq!(
        request(&admin)
            .header("range", "bytes=9999-")
            .send()
            .await
            .unwrap()
            .status(),
        416
    );
    assert_eq!(request("").send().await.unwrap().status(), 401);
    let image = hub
        .client
        .get(format!("{}/128.png", asset(&icon)))
        .header("cookie", &admin)
        .send()
        .await
        .unwrap();
    assert_eq!(image.headers()["content-type"], "image/png");
    assert!(image.bytes().await.unwrap().starts_with(b"\x89PNG"));
    assert!(
        !hub.client
            .get(asset(&icon))
            .header("cookie", &admin)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let pad = json!({"id":"bell","label":"Doorbell","sound":sound,"icon":icon,"route":"both","monitor":0.5,"mic":0.7});
    let post = |path: &str, body| hub.post(path, &admin, body).send();
    let mut invalid = pad.clone();
    invalid["sound"] = json!(icon);
    assert_eq!(post("audio/pad", invalid).await.unwrap().status(), 422);
    assert_eq!(post("audio/pad", pad.clone()).await.unwrap().status(), 204);
    assert_eq!(
        post(
            "audio/settings",
            json!({"monitor":1.1,"mic":0,"duck":false})
        )
        .await
        .unwrap()
        .status(),
        422
    );
    let board: Value = hub.get("audio", &admin).await.json().await.unwrap();
    assert_eq!(board["pads"][0], pad);
    assert_eq!(
        post("audio/play", json!({"id":"bell"}))
            .await
            .unwrap()
            .status(),
        503
    );
    for (profile, button, expected) in [
        ("studio", "bell", 403),
        ("audio", "other", 403),
        ("audio", "bell", 200),
    ] {
        let window:Value=post("pair/open",json!({"name":"Tablet","scopes":["surface:press"],"profiles":[profile],"buttons":[button]})).await.unwrap().json().await.unwrap();
        let (token, pin) = window["url"]
            .as_str()
            .unwrap()
            .split_once("#pair=")
            .unwrap()
            .1
            .split_once("&fingerprint=")
            .unwrap();
        let cookie = hub.cookies(
            post("pair/browser", json!({"token":token,"fingerprint":pin}))
                .await
                .unwrap(),
        );
        assert_eq!(request(&cookie).send().await.unwrap().status(), expected);
        assert_eq!(
            request(&cookie)
                .header("if-none-match", format!("\"{}\"", &sound[7..]))
                .send()
                .await
                .unwrap()
                .status(),
            if expected == 200 { 304 } else { 403 }
        );
        assert_eq!(
            hub.post("audio/pad", &cookie, pad.clone())
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }
    let saved: Value = serde_json::from_slice(
        &std::fs::read(hub._dir.path().join("spil.d/soundboard.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["pads"], board["pads"]);
    assert_eq!(saved["settings"]["monitor"], 1.0);
    assert_eq!(
        post("audio/remove", json!({"id":"bell"}))
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        post("audio/play", json!({"id":"bell"}))
            .await
            .unwrap()
            .status(),
        404
    );
}
