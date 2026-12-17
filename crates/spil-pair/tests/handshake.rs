#![allow(clippy::unwrap_used)]

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use spil_pair::{Challenge, Client, Confirmation, Error, Grant, Offer, Proof, Server, Verified};

const PIN: &str = "001357";
const MACHINE: &str = "desk_pc-1";
const FINGERPRINT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const EXPORTER: &[u8; 32] = &[91; 32];
const CSR: &[u8] = &[48, 3, 0, 254, 1];
const CERT: &[u8] = &[48, 3, 0, 255, 2];

fn client() -> (Client, Offer) {
    Client::start(PIN, MACHINE, FINGERPRINT, EXPORTER, CSR.to_vec()).unwrap()
}

fn server(offer: Offer) -> (Server, Challenge) {
    Server::start(PIN, MACHINE, FINGERPRINT, EXPORTER, offer).unwrap()
}

fn verified() -> (Confirmation, Verified) {
    let (client, offer) = client();
    let (server, challenge) = server(offer);
    let (confirmation, proof) = client.respond(challenge).unwrap();
    (confirmation, server.verify(proof).unwrap())
}

fn wire<T: Serialize + DeserializeOwned>(message: &T) -> T {
    let frame = serde_json::to_string(message).unwrap();
    assert!(!frame.contains(PIN));
    assert!(!frame.contains(&serde_json::to_string(EXPORTER).unwrap()));
    serde_json::from_str(&frame).unwrap()
}

fn replace<T: Serialize + DeserializeOwned>(message: &T, field: &str, value: Value) -> T {
    let mut frame = serde_json::to_value(message).unwrap();
    frame[field] = value;
    serde_json::from_value(frame).unwrap()
}

#[test]
fn leading_zero_pin_round_trips_public_der_over_json() {
    let (client, offer) = client();
    let (server, challenge) = Server::start(
        PIN,
        MACHINE,
        &FINGERPRINT.to_uppercase(),
        EXPORTER,
        wire(&offer),
    )
    .unwrap();
    let (confirmation, proof) = client.respond(wire(&challenge)).unwrap();
    let verified = server.verify(wire(&proof)).unwrap();
    assert_eq!(verified.csr(), CSR);
    let grant = verified.issue(CERT.to_vec()).unwrap();
    assert_eq!(confirmation.finish(wire(&grant)).unwrap(), CERT);
}

#[test]
fn both_sides_require_exactly_six_ascii_digits() {
    let (_, offer) = client();
    for bad in [
        "",
        "01357",
        "0013570",
        " 01357",
        "+01357",
        "00a357",
        "１２３４５６",
        "é1357",
    ] {
        assert_eq!(
            Client::start(bad, MACHINE, FINGERPRINT, EXPORTER, CSR.to_vec()).unwrap_err(),
            Error::InvalidPin
        );
        assert_eq!(
            Server::start(bad, MACHINE, FINGERPRINT, EXPORTER, wire(&offer)).unwrap_err(),
            Error::InvalidPin
        );
    }
}

#[test]
fn rejects_malformed_binding_inputs() {
    let (_, offer) = client();
    for bad in [&FINGERPRINT[..63], &"g".repeat(64), &"a".repeat(65)] {
        assert_eq!(
            Client::start(PIN, MACHINE, bad, EXPORTER, CSR.to_vec()).unwrap_err(),
            Error::InvalidFingerprint
        );
        assert_eq!(
            Server::start(PIN, MACHINE, bad, EXPORTER, wire(&offer)).unwrap_err(),
            Error::InvalidFingerprint
        );
    }
    for bad in ["", "Bad", "desk/pc", &"a".repeat(65)] {
        assert_eq!(
            Client::start(PIN, bad, FINGERPRINT, EXPORTER, CSR.to_vec()).unwrap_err(),
            Error::InvalidMachine
        );
        assert_eq!(
            Server::start(PIN, bad, FINGERPRINT, EXPORTER, wire(&offer)).unwrap_err(),
            Error::InvalidMachine
        );
    }
}

#[test]
fn mismatched_pin_machine_fingerprint_or_exporter_never_gets_a_proof() {
    for (pin, machine, fingerprint, exporter) in [
        ("101357", MACHINE, FINGERPRINT, EXPORTER),
        (PIN, "other", FINGERPRINT, EXPORTER),
        (PIN, MACHINE, &"a".repeat(64), EXPORTER),
        (PIN, MACHINE, FINGERPRINT, &[92; 32]),
    ] {
        let (client, offer) = client();
        let (_, challenge) = Server::start(pin, machine, fingerprint, exporter, offer).unwrap();
        assert_eq!(
            client.respond(challenge).unwrap_err(),
            Error::Authentication
        );
    }
}

#[test]
fn substituted_csr_breaks_authentication() {
    let (client, offer) = client();
    let (_, challenge) = server(replace(&offer, "csr", json!([48, 3, 0, 254, 2])));
    assert_eq!(
        client.respond(challenge).unwrap_err(),
        Error::Authentication
    );
}

#[test]
fn rejects_malformed_shares_and_reflection() {
    let (client, offer) = client();
    let reflected = json!(offer)["share"].clone();
    for bad in [vec![], vec![65; 32], vec![65; 34], vec![66; 33], {
        let mut weak = vec![0; 33];
        weak[0] = 65;
        weak
    }] {
        let invalid = replace(&offer, "share", json!(bad));
        assert!(Server::start(PIN, MACHINE, FINGERPRINT, EXPORTER, invalid).is_err());
    }
    let (_, challenge) = server(offer);
    assert!(
        client
            .respond(replace(&challenge, "share", reflected))
            .is_err()
    );
}

#[test]
fn challenge_cannot_be_reflected_as_proof() {
    let (_, offer) = client();
    let (server, challenge) = server(offer);
    let reflected: Proof = serde_json::from_value(json!({"tag": json!(challenge)["tag"]})).unwrap();
    assert_eq!(server.verify(reflected).unwrap_err(), Error::Authentication);
}

#[test]
fn replayed_offer_and_proof_do_not_authenticate_twice() {
    let (client, offer) = client();
    let (first, challenge) = server(wire(&offer));
    let (second, _) = server(offer);
    let (_, proof) = client.respond(challenge).unwrap();
    assert!(first.verify(wire(&proof)).is_ok());
    assert_eq!(second.verify(proof).unwrap_err(), Error::Authentication);
}

#[test]
fn rejects_replayed_challenge_and_grant() {
    let (_, offer) = client();
    let (_, challenge) = server(offer);
    assert_eq!(
        client().0.respond(challenge).unwrap_err(),
        Error::Authentication
    );
    let grant = verified().1.issue(CERT.to_vec()).unwrap();
    assert_eq!(
        verified().0.finish(grant).unwrap_err(),
        Error::Authentication
    );
}

#[test]
fn certificate_substitution_fails() {
    let (confirmation, verified) = verified();
    let grant = verified.issue(CERT.to_vec()).unwrap();
    let altered = replace(&grant, "cert", json!([48, 3, 0, 255, 3]));
    assert_eq!(
        confirmation.finish(altered).unwrap_err(),
        Error::Authentication
    );
}

#[test]
fn refuses_missing_or_oversized_der() {
    for bad in [vec![], vec![0; 8_001]] {
        assert_eq!(
            Client::start(PIN, MACHINE, FINGERPRINT, EXPORTER, bad.clone()).unwrap_err(),
            Error::InvalidPayload
        );
        let invalid = replace(&client().1, "csr", json!(bad));
        assert_eq!(
            Server::start(PIN, MACHINE, FINGERPRINT, EXPORTER, invalid).unwrap_err(),
            Error::InvalidPayload
        );
        assert_eq!(verified().1.issue(bad).unwrap_err(), Error::InvalidPayload);
    }
}

#[test]
fn largest_outbound_frames_fit_the_hubs_32_kib_limit() {
    let der = vec![255; 8_000];
    let (_, offer) = Client::start(PIN, MACHINE, FINGERPRINT, EXPORTER, der.clone()).unwrap();
    assert!(serde_json::to_vec(&offer).unwrap().len() <= 32 * 1024);
    let grant = verified().1.issue(der).unwrap();
    assert!(serde_json::to_vec(&grant).unwrap().len() <= 32 * 1024);
}

#[test]
fn debug_and_json_do_not_disclose_internal_state() {
    let (client, offer) = client();
    let (server, challenge) = server(wire(&offer));
    assert_eq!(
        format!("{client:?} {server:?}"),
        "Client { .. } Server { .. }"
    );
    let (confirmation, proof) = client.respond(wire(&challenge)).unwrap();
    let verified = server.verify(wire(&proof)).unwrap();
    assert_eq!(
        format!("{verified:?} {confirmation:?}"),
        "Verified { .. } Confirmation { .. }"
    );
    let grant = verified.issue(CERT.to_vec()).unwrap();
    for (frame, fields) in [
        (json!(offer), &["share", "csr"][..]),
        (json!(challenge), &["share", "tag"]),
        (json!(proof), &["tag"]),
        (json!(grant), &["cert", "tag"]),
    ] {
        assert_eq!(frame.as_object().unwrap().len(), fields.len());
        assert!(fields.iter().all(|field| frame[field].is_array()));
    }
}

#[test]
fn frames_reject_extra_fields_and_truncated_tags() {
    let (_, offer) = client();
    let (_, challenge) = server(wire(&offer));
    assert!(serde_json::from_value::<Proof>(json!(challenge)).is_err());
    assert!(serde_json::from_value::<Grant>(json!({"tag": [1], "cert": CERT})).is_err());
    assert!(serde_json::from_value::<Challenge>(json!(offer)).is_err());
}
