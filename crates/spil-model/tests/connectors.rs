#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use spil_model::config::Config;

fn config(value: Value) -> Config {
    let parsed = serde_json::from_value(value);
    assert!(parsed.is_ok(), "{parsed:?}");
    parsed.unwrap()
}

fn reject(value: Value, location: &str) {
    let errors = config(value).validate().unwrap_err();
    assert!(errors.iter().any(|e| e.location == location), "{errors:?}");
    assert!(!format!("{errors:?}").contains("do-not-print"));
}

#[test]
fn typed_connectors_round_trip_without_adding_empty_allow_lists() {
    let value = json!({"connectors": {
        "ha":{"type":"home_assistant","id":"ha","url":"wss://home.local/api/websocket","token":{"secret":"ha_token"}},
        "notify":{"type":"webhook","id":"notify","url":"http://[::1]:8000/post"},
        "wake":{"type":"wake_on_lan","id":"wake","members":{"desk":{"mac":"aa:bb:00:11:22:FF","destination":"255.255.255.255:9"}}},
        "lab":{"type":"external","id":"lab","token":{"secret":"lab_key"}}
    }});
    let parsed = config(value.clone());
    assert_eq!(parsed.validate(), Ok(()));
    assert_eq!(serde_json::to_value(parsed).unwrap(), value);
}

#[test]
fn connector_namespace_is_unambiguous() {
    for id in ["pc", "mock", "obs", "desk", "linux", "desk.home"] {
        reject(
            json!({
                "machines":{"desk":{"id":"desk","members":["linux"]}},
                "connectors":{(id):{"type":"external","id":id,"token":{"secret":"ref"}}}
            }),
            &format!("connectors/{id}"),
        );
    }
    reject(
        json!({"connectors":{"lab":{"type":"external","id":"other","token":{"secret":"ref"}}}}),
        "connectors/lab",
    );
}

#[test]
fn invalid_urls_are_rejected_without_echoing_credentials() {
    for url in [
        "wss://home.local",
        "file:///tmp/x",
        "https://",
        "https://@host",
        "https:host",
        "https:///host",
        "https://host/path\n",
        "not a url",
        "http://do-not-print@host",
        "http://:do-not-print@host",
        "https://host/path?token=do-not-print",
        "https://host/path#do-not-print",
    ] {
        reject(
            json!({"connectors":{"hook":{"type":"webhook","id":"hook","url":url}}}),
            "connectors/hook",
        );
    }
    for url in [
        "https://home.local",
        "ws://host?",
        "wss://host#",
        "ws://do-not-print@host",
    ] {
        reject(
            json!({"connectors":{"ha":{"type":"home_assistant","id":"ha","url":url,"token":{"secret":"ha"}}}}),
            "connectors/ha",
        );
    }
}

#[test]
fn debug_does_not_expose_unvalidated_endpoint_credentials() {
    let draft = config(json!({"connectors":{
        "hook":{"id":"hook","type":"webhook","url":"https://host?key=do-not-print"},
        "ha":{"id":"ha","type":"home_assistant","url":"ws://user:do-not-print@host","token":{"secret":"ha_key"}}
    }}));
    assert!(!format!("{draft:?}").contains("do-not-print"));
}

#[test]
fn credential_fields_accept_only_references() {
    for connector in [
        json!({"type":"external","id":"x","token":"do-not-print"}),
        json!({"type":"external","id":"x","token":["key"]}),
        json!({"type":"home_assistant","id":"x","url":"ws://host","token":{"secret":"key","value":"do-not-print"}}),
        json!({"type":"webhook","id":"x","url":"http://host","secrets":["do-not-print"]}),
        json!({"type":"webhook","id":"x","url":"http://host","password":"do-not-print"}),
        json!({"type":"wake_on_lan","id":"x","members":{"desk":{"mac":"00:11:22:33:44:55","destination":"1.2.3.4:9","password":"do-not-print"}}}),
    ] {
        let error =
            serde_json::from_value::<Config>(json!({"connectors":{"x":connector}})).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("do-not-print"));
    }
}

#[test]
fn allow_lists_reject_duplicates_and_empty_member_names() {
    reject(
        json!({"connectors":{"hook":{"type":"webhook","id":"hook","url":"https://host","secrets":[{"secret":"key"},{"secret":"key"}]}}}),
        "connectors/hook",
    );
    reject(
        json!({"connectors":{"wake":{"type":"wake_on_lan","id":"wake","members":{" ":{"mac":"01:02:03:04:05:06","destination":"10.0.0.255:9"}}}}}),
        "connectors/wake",
    );
}

fn wake(mac: &str, destination: &str) -> Value {
    json!({"connectors":{"wake":{"type":"wake_on_lan","id":"wake","members":{
        "desk":{"mac":mac,"destination":destination}
    }}}})
}

#[test]
fn wake_targets_require_six_hex_octets_and_an_ipv4_udp_destination() {
    for mac in [
        "01:02:03:04:05",
        "01:02:03:04:05:06:07",
        "01:02:03:04:05:zz",
        "1:2:3:4:5:6",
        "+1:02:03:04:05:06",
    ] {
        reject(wake(mac, "192.168.1.255:9"), "connectors/wake");
    }
    for destination in [
        "localhost:9",
        "[::1]:9",
        "10.0.0.1:0",
        "10.0.0.1:65536",
        "10.0.0.1",
    ] {
        reject(wake("01:02:03:04:05:06", destination), "connectors/wake");
    }
    let mut value = wake("01:02:03:04:05:06", "10.0.0.255:9");
    value["buttons"] = json!({"power":{"id":"power","actions":[{"connector":"wake","action":"wake","params":{"member":"missing"}}]}});
    reject(value, "buttons/power");
}

#[test]
fn webhook_references_are_scoped_even_in_variants_and_overrides() {
    let mut value = json!({
        "connectors":{"hook":{"type":"webhook","id":"hook","url":"https://hook","secrets":[{"secret":"allowed"}]}},
        "buttons":{"go":{"id":"go","actions":[{"connector":"hook","action":"send","params":{
            "headers":{"Authorization":{"secret":"allowed"},"Content-Type":"application/json"},
            "body":[{"token":{"secret":"allowed"}}]
        }}]}}
    });
    assert_eq!(config(value.clone()).validate(), Ok(()));
    let bad = json!({"connector":"hook","action":"send","params":{"body":[{"secret":"other"}]}});
    value["buttons"]["go"]["variants"] =
        json!([{"when":{"state":"pc.os","exists":true},"actions":[bad]}]);
    reject(value.clone(), "buttons/go");
    value["buttons"]["go"]["variants"] = json!([]);
    value["pages"] = json!({"home":{"id":"home"}});
    value["profiles"] = json!({"base":{"id":"base","home":"home","overrides":{"buttons":{"go":{"actions":[bad]}}}}});
    reject(value.clone(), "profiles/base");
    value["profiles"] = json!({});
    for params in [
        json!({"headers":{"aUtHoRiZaTiOn":"do-not-print"}}),
        json!({"headers":{"X-Auth-Token":"do-not-print"}}),
        json!({"body":{"access_token":"do-not-print"}}),
        json!({"body":{"password":"do-not-print"}}),
        json!({"body":{"secret":"allowed","value":"do-not-print"}}),
    ] {
        value["buttons"]["go"]["actions"][0]["params"] = params;
        reject(value.clone(), "buttons/go");
    }
}
