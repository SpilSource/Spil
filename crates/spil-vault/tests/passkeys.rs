#![allow(clippy::unwrap_used)]

use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use rcgen::{KeyPair, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use spil_vault::Passkeys;
use sqlx::SqlitePool;

const ORIGIN: &str = "https://hub.example.org:7420";
const RP: &str = "hub.example.org";
const ID: &[u8] = b"test credential";

fn signing_key() -> KeyPair {
    KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap()
}

async fn setup() -> (SqlitePool, Passkeys) {
    let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let passkeys = Passkeys::open(pool.clone(), ORIGIN).await.unwrap();
    (pool, passkeys)
}

fn browser_response(start: &Value, response: Value) -> Value {
    json!({
        "challenge_id": start["challenge_id"],
        "credential": {
            "id": B64.encode(ID), "rawId": B64.encode(ID), "type": "public-key",
            "clientExtensionResults": {}, "response": response,
        }
    })
}

fn register(key: &KeyPair, start: &Value) -> Value {
    let client = json!({
        "type": "webauthn.create", "challenge": start["options"]["challenge"], "origin": ORIGIN
    });
    let mut auth = Sha256::digest(RP).to_vec();
    auth.push(0x45); // User present + verified + attested credential data.
    auth.extend([0; 20]); // Counter and AAGUID.
    auth.extend((ID.len() as u16).to_be_bytes());
    auth.extend(ID);
    // CBOR COSE_Key: EC2, ES256, P-256, x, y.
    let public = key.public_key_raw();
    auth.extend([0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 32]);
    auth.extend(&public[1..33]);
    auth.extend([0x22, 0x58, 32]);
    auth.extend(&public[33..]);
    let mut attestation = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
    attestation.push(auth.len().try_into().unwrap());
    attestation.extend(auth);
    browser_response(
        start,
        json!({
            "clientDataJSON": B64.encode(client.to_string()),
            "attestationObject": B64.encode(attestation), "transports": ["internal"]
        }),
    )
}

fn login(key: &KeyPair, start: &Value, count: u32, origin: &str, cross: bool) -> Value {
    let client = json!({
        "type": "webauthn.get", "challenge": start["options"]["challenge"],
        "origin": origin, "crossOrigin": cross
    })
    .to_string();
    let mut auth = Sha256::digest(RP).to_vec();
    auth.push(5);
    auth.extend(count.to_be_bytes());
    let mut signed = auth.clone();
    signed.extend(Sha256::digest(&client));
    browser_response(
        start,
        json!({
            "clientDataJSON": B64.encode(client), "authenticatorData": B64.encode(auth),
            "signature": B64.encode(key.sign(&signed).unwrap()), "userHandle": null,
        }),
    )
}

#[tokio::test]
async fn requires_an_https_dns_origin() {
    let (pool, _) = setup().await;
    for bad in [
        "http://hub.example.org",
        "https://127.0.0.1",
        "https://[::1]",
        "https://localhost",
        "https://a@hub.example.org",
        "https://hub.example.org/path",
        "https://hub.example.org?x",
        "https://hub.example.org#fragment",
    ] {
        assert!(Passkeys::open(pool.clone(), bad).await.is_err(), "{bad}");
    }
}

#[tokio::test]
async fn empty_and_malformed_logins_fail() {
    let (_, keys) = setup().await;
    assert!(keys.start_login().await.is_err());
    assert!(keys.finish_login(json!({})).await.is_err());
    assert!(keys.start_register("").await.is_err());
}

#[tokio::test]
async fn registration_is_device_bound_single_use_and_bounded() {
    let (_, keys) = setup().await;
    let key = signing_key();
    let start = keys.start_register("device").await.unwrap();
    let response = register(&key, &start);
    assert!(
        keys.finish_register("other", response.clone())
            .await
            .is_err()
    );
    assert!(keys.finish_register("device", response).await.is_err());
    let start = keys.start_register("device").await.unwrap();
    let invalid = json!({"challenge_id": start["challenge_id"], "credential": {}});
    assert!(keys.finish_register("device", invalid).await.is_err());
    assert!(
        keys.finish_register("device", register(&key, &start))
            .await
            .is_err()
    );
    let first = keys.start_register("device").await.unwrap();
    for _ in 1..64 {
        keys.start_register("device").await.unwrap();
    }
    assert!(keys.start_register("device").await.is_err());
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(181)).await;
    assert!(
        keys.finish_register("device", register(&key, &first))
            .await
            .is_err()
    );
    tokio::time::resume();
    keys.start_register("device").await.unwrap();
    keys.start_register("another").await.unwrap();
}

#[tokio::test]
async fn native_json_registration_login_and_counter_persistence() {
    let (pool, keys) = setup().await;
    let key = signing_key();
    let start = keys.start_register("device").await.unwrap();
    assert!(start["challenge_id"].is_string());
    assert_eq!(start["options"]["rp"]["id"], RP);
    assert_eq!(
        start["options"]["authenticatorSelection"]["userVerification"],
        "required"
    );
    let user = &start["options"]["user"]["id"];
    assert!(user.is_string());
    let response = register(&key, &start);
    keys.finish_register("device", response.clone())
        .await
        .unwrap();
    assert!(keys.finish_register("device", response).await.is_err());
    let other_rp = Passkeys::open(pool.clone(), "https://other.example.org")
        .await
        .unwrap();
    assert!(other_rp.start_login().await.is_err());
    let keys = Passkeys::open(pool.clone(), ORIGIN).await.unwrap();
    let next = keys.start_register("another").await.unwrap();
    assert_eq!(&next["options"]["user"]["id"], user);
    assert_eq!(
        next["options"]["excludeCredentials"][0]["id"],
        B64.encode(ID)
    );
    assert!(
        keys.finish_register("another", register(&key, &next))
            .await
            .is_err()
    );
    let start = keys.start_login().await.unwrap();
    assert_eq!(start["options"]["rpId"], RP);
    assert_eq!(start["options"]["userVerification"], "required");
    assert_eq!(
        start["options"]["allowCredentials"][0]["id"],
        B64.encode(ID)
    );
    let stale = keys.start_login().await.unwrap();
    let mut response = login(&key, &start, 2, ORIGIN, false);
    response["credential"]["response"]["userHandle"] = user.clone();
    keys.finish_login(response.clone()).await.unwrap();
    assert!(keys.finish_login(response).await.is_err());
    assert!(
        keys.finish_login(login(&key, &stale, 1, ORIGIN, false))
            .await
            .is_err()
    );
    let keys = Passkeys::open(pool, ORIGIN).await.unwrap();
    let start = keys.start_login().await.unwrap();
    assert!(
        keys.finish_login(login(&key, &start, 2, ORIGIN, false))
            .await
            .is_err()
    );
    let start = keys.start_login().await.unwrap();
    keys.finish_login(login(&key, &start, 3, ORIGIN, false))
        .await
        .unwrap();
}

#[tokio::test]
async fn rejects_wrong_signature_origin_user_and_replayed_failures() {
    let (_, keys) = setup().await;
    let key = signing_key();
    let start = keys.start_register("device").await.unwrap();
    keys.finish_register("device", register(&key, &start))
        .await
        .unwrap();
    let start = keys.start_login().await.unwrap();
    let forged = login(&signing_key(), &start, 0, ORIGIN, false);
    assert!(keys.finish_login(forged).await.is_err());
    assert!(
        keys.finish_login(login(&key, &start, 0, ORIGIN, false))
            .await
            .is_err()
    );
    for (origin, cross) in [("https://hub.example.org", false), (ORIGIN, true)] {
        let start = keys.start_login().await.unwrap();
        assert!(
            keys.finish_login(login(&key, &start, 0, origin, cross))
                .await
                .is_err()
        );
    }
    let start = keys.start_login().await.unwrap();
    let mut response = login(&key, &start, 0, ORIGIN, false);
    response["credential"]["response"]["userHandle"] = json!(B64.encode([0; 16]));
    assert!(keys.finish_login(response).await.is_err());
    let start = keys.start_login().await.unwrap();
    keys.finish_login(login(&key, &start, 0, ORIGIN, false))
        .await
        .unwrap();
}
