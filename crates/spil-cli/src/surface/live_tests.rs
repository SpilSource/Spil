use super::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use spil_pki::HubIdentity;
use spil_protocol::{SecretString, methods::LayoutInfo};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::{accept_hdr_async, tungstenite::Message as Frame};

async fn probe(pin_matches: bool, scopes: Value) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let identity = HubIdentity::open(dir.path(), &[], None)?;
    let pin = if pin_matches {
        identity.fingerprint()
    } else {
        "0".repeat(64)
    };
    let server = TlsAcceptor::from(std::sync::Arc::new(identity.server_config()?));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?.to_string();
    let pad = serde_json::from_value(tests::manifest())?;
    let peer = async {
        for round in 0..2 {
            let tls = server.accept(listener.accept().await.unwrap().0).await;
            if !pin_matches {
                assert!(tls.is_err());
                return;
            }
            let mut socket = accept_hdr_async(
                tls.unwrap(),
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request, reply| {
                    assert_eq!(req.uri(), "/surface");
                    Ok(reply)
                },
            )
            .await
            .unwrap();
            let parse = |frame: Frame| serde_json::from_slice::<Value>(&frame.into_data()).unwrap();
            let hello = parse(socket.next().await.unwrap().unwrap());
            assert_eq!(hello["jsonrpc"], "2.0");
            assert_eq!(hello["method"], "session.hello");
            let params = &hello["params"];
            assert_eq!(params["role"], "surface");
            assert_eq!(params["kind"], "desk");
            assert_eq!(params["capabilities"]["surfaces"], json!([pad]));
            assert_eq!(
                params["credential"],
                json!({"type":"bearer","token":"test-only"})
            );
            let welcome = json!({"jsonrpc":"2.0","id":hello["id"],"result":{
                "hub_id":"test","hub_version":"1","negotiated_version":1,
                "node_id":"fixture","scopes":scopes
            }});
            socket.send(Frame::text(welcome.to_string())).await.unwrap();
            if scopes == json!([]) {
                assert!(!matches!(socket.next().await, Some(Ok(Frame::Text(_)))));
                return;
            }
            for seq in 1..=2 - round {
                if seq == 2 {
                    let input = parse(socket.next().await.unwrap().unwrap());
                    assert_eq!(input["method"], "input.event");
                    assert_eq!(input["params"]["surface"], "pad");
                    assert_eq!(input["params"]["event"]["type"], "up");
                    let id = input["params"]["control"].as_str().unwrap();
                    assert!(!id.is_empty() && id != "probe-0" && id != "dial");
                }
                let request = parse(socket.next().await.unwrap().unwrap());
                assert_eq!(request["method"], "state.snapshot");
                assert_eq!(request["params"]["stream"], "layout");
                for message in [
                    json!({"jsonrpc":"2.0","id":request["id"],"result":{"stream":"layout","seq":0,"entries":{}}}),
                    json!({"jsonrpc":"2.0","method":"layout.changed","params":LayoutInfo::default()}),
                    json!({"jsonrpc":"2.0","method":"render.diff","params":{"surface":"pad","seq":seq,"controls":[
                        {"control":"probe-0","content":{"type":"clear"}},
                        {"control":"dial","content":{"type":"clear"}}
                    ]}}),
                ] {
                    socket.send(Frame::text(message.to_string())).await.unwrap();
                }
            }
            assert!(matches!(socket.next().await, Some(Ok(Frame::Close(_)))));
        }
    };
    let client = live::check(&pad, &addr, &pin, SecretString::new("test-only"));
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(client, peer)
    })
    .await
    .context("test peer timed out")?;
    result
}

#[tokio::test]
async fn pinned_wss_reconnects_without_activating_a_control() {
    let result = probe(true, json!(["surface:press"])).await;
    assert!(result.is_ok(), "{result:?}");
}

#[tokio::test]
async fn requires_pin_and_scope_before_probing() {
    for (matches, reason) in [(false, "fingerprint"), (true, "surface:press")] {
        let err = probe(matches, json!([])).await.unwrap_err();
        assert!(format!("{err:#}").contains(reason), "{err:#}");
    }
}
