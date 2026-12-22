use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[test]
fn idle_budget_accounts_for_slow_trickles_after_grace() {
    assert_eq!(budget(Duration::ZERO, 0), Ok(Duration::from_secs(5)));
    assert_eq!(
        budget(Duration::from_secs(4), 16),
        Ok(Duration::from_secs(1))
    );
    assert_eq!(budget(Duration::from_secs(5), 16), Err(ErrorKind::Slow));
    assert_eq!(
        budget(Duration::from_secs(6), 7 * 8192),
        Ok(Duration::from_secs(1))
    );
    assert_eq!(
        budget(Duration::from_secs(6), 20 * 8192),
        Ok(Duration::from_secs(5))
    );
}

// Exercise the real transport with a local peer and a deliberately unresolvable
// name. Only this fixture supplies addresses directly, below the policy gate.
async fn exchange(
    reply: &str,
    limit: usize,
    tag: Option<&str>,
) -> (Result<Hop, ErrorKind>, String, Vec<String>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer = server.local_addr().unwrap();
    let url = Url::parse(&format!(
        "http://fixture.invalid:{}/icons/a?q=private",
        peer.port()
    ))
    .unwrap();
    let serve = async {
        let (socket, _) = server.accept().await.unwrap();
        let mut reader = BufReader::new(socket);
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut request).await.unwrap(), 0);
        }
        reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        request
    };
    let mut trace = Vec::new();
    let addresses = [peer];
    let get = request(&url, &addresses, limit, tag, None, &mut trace);
    let (result, wire) = tokio::select! {
        result = async { tokio::join!(get, serve) } => result,
        _ = tokio::time::sleep(Duration::from_secs(3)) => (Err(ErrorKind::Timeout), String::new()),
    };
    (result, wire, trace)
}

#[tokio::test]
async fn private_https_requires_the_exact_leaf_before_sending_a_request() {
    let dir = tempfile::tempdir().unwrap();
    let identity =
        spil_pki::HubIdentity::open(dir.path(), &["fixture.invalid".into()], None).unwrap();
    let acceptor =
        tokio_rustls::TlsAcceptor::from(std::sync::Arc::new(identity.server_config().unwrap()));
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer = server.local_addr().unwrap();
    let url = Url::parse(&format!("https://fixture.invalid:{}/asset", peer.port())).unwrap();
    for (pin, allowed) in [
        (Some(identity.fingerprint()), true),
        (Some("00".repeat(32)), false),
        (None, false),
    ] {
        let serve = async {
            let (socket, _) = server.accept().await.unwrap();
            let Ok(tls) = acceptor.accept(socket).await else {
                return false;
            };
            let mut reader = BufReader::new(tls);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
            }
            reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .await
                .unwrap();
            reader.get_mut().shutdown().await.unwrap();
            true
        };
        let fetch = async { request(&url, &[peer], 8, None, pin.as_deref(), &mut vec![]).await };
        let (response, sent) =
            timeout(Duration::from_secs(5), async { tokio::join!(fetch, serve) })
                .await
                .unwrap();
        assert_eq!(sent, allowed);
        assert_eq!(response.is_ok(), allowed, "{response:?}");
    }
}

#[tokio::test]
async fn pinned_get_is_private_and_conditional() {
    let (result, wire, trace) = exchange("HTTP/1.1 200 OK\r\nContent-Length: 4\r\nETag: W/\"new\"\r\nContent-Type: text/html\r\n\r\ndata", 4, Some("\"old\"")).await;
    assert_eq!(
        result,
        Ok(Hop::Body(Some(b"data".to_vec()), Some("W/\"new\"".into())))
    );
    let headers = wire.to_ascii_lowercase();
    for expected in [
        "get /icons/a?q=private http/1.1",
        "host: fixture.invalid:",
        "user-agent: spil-hub",
        "accept-encoding: identity",
        "if-none-match: \"old\"",
    ] {
        assert!(headers.contains(expected), "{wire}");
    }
    for forbidden in ["referer:", "authorization:", "cookie:", "x-spil-"] {
        assert!(!headers.contains(forbidden));
    }
    let trace = trace.join(" ");
    assert!(trace.contains("127.0.0.1") && trace.contains("200"));
    assert!(!trace.contains("private") && !trace.contains("new"));
    let reply = "HTTP/1.1 304 Not Modified\r\n\r\n";
    assert_eq!(
        exchange(reply, 1, Some("\"v1\"")).await.0,
        Ok(Hop::Body(None, Some("\"v1\"".into())))
    );
    assert_eq!(
        exchange(reply, 1, None).await.0,
        Err(ErrorKind::Status(304))
    );
}

#[tokio::test]
async fn size_is_enforced_on_declared_chunked_and_eof_bodies() {
    for response in [
        "HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n",
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n3\r\ncde\r\n0\r\n\r\n",
        "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nabcde",
    ] {
        assert_eq!(
            exchange(response, 4, None).await.0,
            Err(ErrorKind::TooLarge(4))
        );
    }
    for (response, error) in [
        (
            "200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 1\r\n\r\nx",
            ErrorKind::Encoding,
        ),
        ("206 Partial Content\r\n\r\n", ErrorKind::Status(206)),
        ("404 Not Found\r\n\r\n", ErrorKind::Status(404)),
        ("200 OK\r\nContent-Length: 4\r\n\r\nx", ErrorKind::Transport),
    ] {
        assert_eq!(
            exchange(&format!("HTTP/1.1 {response}"), 4, None).await.0,
            Err(error)
        );
    }
}

#[tokio::test]
async fn redirects_are_manual_and_parsed_as_asset_urls() {
    for code in [301, 302, 303, 307, 308] {
        let reply = format!(
            "HTTP/1.1 {code} Redirect\r\nLocation: ../b\r\nSet-Cookie: token=value\r\n\r\n"
        );
        let result = exchange(&reply, 1, None).await.0;
        assert!(
            matches!(result, Ok(Hop::Redirect(next)) if next.path() == "/b" && next.query().is_none())
        );
    }
    for location in [
        "ftp://host/file",
        "file:///etc/hosts",
        "https://user:pass@example.org",
        "/a#fragment",
        "",
        &"a".repeat(2050),
    ] {
        let reply = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\n\r\n");
        assert_eq!(exchange(&reply, 1, None).await.0, Err(ErrorKind::Redirect));
    }
    let reply =
        "HTTP/1.1 302 Found\r\nLocation: https://person:secret@example.org/?q=private\r\n\r\n";
    let (result, _, trace) = exchange(reply, 1, None).await;
    let err = result.unwrap_err();
    assert_eq!(err, ErrorKind::Redirect);
    for sensitive in ["person", "secret", "private"] {
        assert!(!format!("{trace:?} {err} {err:?}").contains(sensitive));
    }
}

#[test]
fn validator_is_a_single_bounded_entity_tag() {
    for valid in ["\"v1\"", "W/\"etag\"", "\"\""] {
        assert!(valid_etag(valid));
    }
    for bad in [
        "*",
        "not-quoted",
        "\"first\", \"second\"",
        "\"bad\r\nx: hdr\"",
        &format!("\"{}\"", "x".repeat(2048)),
    ] {
        assert!(!valid_etag(bad));
    }
}
