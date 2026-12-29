use std::{sync::Arc, time::Duration};

use anyhow::Result;
use serde_json::{Value, json};
use spil_pki::{AgentKey, HubIdentity};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;

use super::super::{Press, run};
use crate::credentials::Credentials;

async fn exchange(reply: &str, wrong_pin: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let hub = HubIdentity::open(&dir.path().join("hub"), &[], None)?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let acceptor = TlsAcceptor::from(Arc::new(hub.server_config()?));
    let key = AgentKey::generate()?;
    let credentials = Credentials {
        machine: "desk-linux".into(),
        hub: listener.local_addr()?.to_string(),
        fingerprint: if wrong_pin {
            "0".repeat(64)
        } else {
            hub.fingerprint()
        },
        cert: hub.issue("desk-linux", &key.csr()?)?,
        key: key.to_der(),
    };
    credentials.save(dir.path())?;
    let args = Press {
        profile: "desk".parse()?,
        button: "tpl.demo.mute".parse()?,
        machine: None,
        data_dir: Some(dir.path().into()),
    };

    let server = async {
        let socket = listener.accept().await.unwrap().0;
        let handshake = acceptor.accept(socket).await;
        if wrong_pin {
            assert!(handshake.is_err());
            return;
        }
        let mut tls = handshake.unwrap();
        assert_eq!(
            tls.get_ref().1.peer_certificates().unwrap()[0].as_ref(),
            credentials.cert
        );
        let mut bytes = vec![];
        while !bytes.ends_with(b"\r\n\r\n") {
            bytes.push(tls.read_u8().await.unwrap());
        }
        let header = String::from_utf8(bytes).unwrap();
        assert!(header.starts_with("POST /api/agent/press HTTP/1.1\r\n"));
        let header = header.to_ascii_lowercase();
        assert!(header.contains("\r\ncontent-type: application/json\r\n"));
        for forbidden in ["authorization", "cookie", "origin", "x-spil-csrf"] {
            assert!(!header.contains(&format!("\r\n{forbidden}:")));
        }
        let length = header
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .unwrap();
        let mut body = vec![0; length.parse().unwrap()];
        tls.read_exact(&mut body).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"profile": "desk", "button": "tpl.demo.mute"})
        );
        if !reply.is_empty() {
            let response =
                format!("HTTP/1.1 {reply}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
            tls.write_all(response.as_bytes()).await.unwrap();
            tls.shutdown().await.unwrap();
        }
    };
    // A replay or redirect would open another connection and stall waiting for TLS.
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(run(args), server)
    })
    .await
    .unwrap();
    result
}

#[tokio::test]
async fn posts_once_with_the_enrolled_identity_and_requires_204() -> Result<()> {
    exchange("204 No Content", false).await?;
    for reply in [
        "200 OK",
        "307 Temporary Redirect\r\nLocation: /other",
        "403 Forbidden",
        "",
    ] {
        assert!(exchange(reply, false).await.is_err(), "{reply}");
    }
    Ok(())
}

#[tokio::test]
async fn wrong_hub_pin_aborts_tls() {
    assert!(exchange("204 No Content", true).await.is_err());
}
