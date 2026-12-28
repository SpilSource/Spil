use super::*;
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

#[test]
fn declares_a_network_action_with_no_destination_parameter() {
    let decl = action();
    assert_eq!(decl.id, "send");
    assert_eq!(decl.side_effect, SideEffect::Network);
    let schema = decl.params_schema;
    assert_eq!(schema["additionalProperties"], false);
    let fields = schema["properties"].as_object().unwrap();
    assert_eq!(fields.len(), 3);
    for key in ["method", "headers", "body"] {
        assert!(fields.contains_key(key));
    }
}

#[test]
fn references_are_structural_and_deduplicated() {
    let params = json!({
        "headers": {"Authorization": {"secret":"auth.token"}},
        "body": [{"x": [{"secret":"other"}, {"secret":"auth.token"}]}, "{secret: ignored}"]
    });
    assert_eq!(
        references(&params).unwrap(),
        BTreeSet::from(["auth.token".into(), "other".into()])
    );
    assert!(
        references(&json!({"body":{"secret":"whole"}}))
            .unwrap()
            .contains("whole")
    );
}

#[test]
fn refuses_ambiguous_references_invalid_shapes_and_destination_overrides() {
    for params in [
        json!([]),
        json!({"method":"CONNECT"}),
        json!({"method":"TRACE"}),
        json!({"method":{"POST":null}}),
        json!({"url":"http://127.0.0.1/other"}),
        json!({"headers":{"X-Key": ["id"]}}),
        json!({"headers":{"X-Key":{"secret":"Bad Id"}}}),
        json!({"body":[{"secret":""}]}),
        json!({"body":{"secret":5}}),
        json!({"body":{"nested":{"secret":"id","other":true}}}),
    ] {
        assert!(references(&params).is_err(), "{params}");
    }
}

#[test]
fn rejects_framing_hop_by_hop_and_ambiguous_headers_before_lookup() {
    for name in [
        "Host",
        "Content-Length",
        "CONTENT_LENGTH",
        "transfer-ENCODING",
        "Transfer_Encoding",
        "Connection",
        "te",
        "Trailer",
        "Upgrade",
        "Expect",
        "Proxy-Authorization",
        "Proxy-Connection",
        "Keep-Alive",
        "bad name",
    ] {
        assert!(
            references(&json!({"headers":{name:{"secret":"token"}}})).is_err(),
            "{name}"
        );
    }
    for headers in [
        json!({"X":"foo","x":"bar"}),
        json!({"X":"a\r\nY: smuggled"}),
    ] {
        assert!(references(&json!({"headers":headers})).is_err());
    }
}

#[test]
fn credential_headers_require_vault_references() {
    for name in ["authorization", "Cookie", "X-API-Key"] {
        assert_eq!(
            references(&json!({"headers":{name:"literal"}})),
            Err(Error::Header)
        );
        assert!(references(&json!({"headers":{name:{"secret":"token"}}})).is_ok());
    }
}

#[tokio::test]
async fn rejects_credentials_and_non_http_destinations_and_never_echoes_the_url() {
    for url in [
        "file:///private",
        "ftp://localhost/private",
        "http://private@localhost",
        "https://:private@localhost",
        "http://localhost/#private",
        "http:///private",
    ] {
        let err = send(url, &json!({}), &BTreeMap::new()).await.unwrap_err();
        assert_eq!(err, Error::Url);
        assert!(!format!("{err:?} {err}").contains("private"));
    }
}

#[tokio::test]
async fn secret_transport_policy_and_substitution_fail_closed() {
    let secrets = BTreeMap::from([("key".into(), SecretString::new("private\r\nBad: header"))]);
    let params = json!({"headers":{"Authorization":{"secret":"key"}}});
    for url in [
        "http://192.0.2.1/",
        "http://localhost.example.invalid/",
        "http://[::]/",
    ] {
        for request in [&params, &json!({"body":[{"key":{"secret":"key"}}]})] {
            assert_eq!(send(url, request, &secrets).await, Err(Error::Insecure));
        }
    }
    for url in [
        "http://127.0.0.1/",
        "http://[::1]/",
        "https://example.invalid/",
    ] {
        assert_eq!(
            send(url, &params, &BTreeMap::new()).await,
            Err(Error::Missing)
        );
        let err = send(url, &params, &secrets).await.unwrap_err();
        assert_eq!(err, Error::Header);
        assert!(!format!("{err:?} {err}").contains("private"));
    }
}

#[tokio::test]
async fn caps_headers_and_json_before_and_after_expansion() {
    let mut deep = Value::Null;
    for _ in 0..40 {
        deep = Value::Array(vec![deep]);
    }
    let headers: BTreeMap<_, _> = (0..33).map(|i| (format!("h{i}"), "val")).collect();
    for params in [
        json!({"body":deep}),
        json!({"body":"a".repeat(65536)}),
        json!({"headers":headers}),
        json!({"headers":{"a":"v".repeat(16384)}}),
    ] {
        assert_eq!(references(&params), Err(Error::Limit));
    }
    let secrets = BTreeMap::from([("large".into(), SecretString::new("\"".repeat(16385)))]);
    for params in [
        json!({"body":[{"secret":"large"},{"secret":"large"}]}),
        json!({"headers":{"X":{"secret":"large"}}}),
    ] {
        assert_eq!(
            send("http://127.0.0.1/", &params, &secrets).await,
            Err(Error::Limit)
        );
    }
}

async fn exchange(params: Value, reply: &str) -> (Result<(), Error>, String, Vec<u8>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://localhost:{port}/hook?q=1");
    let secrets = BTreeMap::from([
        ("auth".into(), SecretString::new("Bearer abc")),
        ("payload".into(), SecretString::new("a\"\n\\b")),
    ]);
    let server = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut reader = BufReader::new(socket);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
        }
        let headers = headers.to_ascii_lowercase();
        let len = headers
            .lines()
            .find_map(|h| h.strip_prefix("content-length: "))
            .map_or(0, |s| s.parse().unwrap());
        let mut body = vec![0; len];
        reader.read_exact(&mut body).await.unwrap();
        reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        (headers, body)
    };
    let (result, (headers, body)) = timeout(Duration::from_secs(3), async {
        tokio::join!(send(&url, &params, &secrets), server)
    })
    .await
    .unwrap();
    (result, headers, body)
}

#[tokio::test]
async fn sends_one_structured_request_with_json_escaping_to_loopback() {
    let params = json!({
        "method":"PATCH",
        "headers":{"Authorization":{"secret":"auth"},"X-Mode":"single"},
        "body":{"events":[true,1,null,{"key":{"secret":"payload"}}],"note":"{secret:auth}"}
    });
    let (result, head, body) = exchange(params, "HTTP/1.1 204 No Content\r\n\r\n").await;
    result.unwrap();
    assert!(head.starts_with("patch /hook?q=1 http/1.1\r\n"));
    assert!(head.contains("\r\nauthorization: bearer abc\r\n"));
    assert!(head.contains("\r\nx-mode: single\r\n"));
    assert!(head.contains("\r\ncontent-type: application/json\r\n"));
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({
            "events":[true,1,null,{"key":"a\"\n\\b"}],"note":"{secret:auth}"
        })
    );
}

#[tokio::test]
async fn rejects_redirects_and_discards_error_payloads() {
    let (result, head, body) = exchange(
        json!({}),
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: /again\r\nContent-Length: 0\r\n\r\n",
    )
    .await;
    assert_eq!(result, Err(Error::Status(307)));
    assert!(head.starts_with("post "));
    assert!(body.is_empty());
    let (result, _, body) = exchange(
        json!({"body":null}),
        "HTTP/1.1 403 private\r\nContent-Length: 7\r\n\r\nprivate",
    )
    .await;
    assert_eq!(body, b"null");
    let err = result.unwrap_err();
    assert_eq!(err, Error::Status(403));
    assert!(!format!("{err:?} {err}").contains("private"));
}
