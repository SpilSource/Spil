//! Hub-side Wake-on-LAN. The member lookup belongs to the hub.

use std::net::{Ipv4Addr, SocketAddrV4};

use schemars::{JsonSchema, schema_for};
use spil_protocol::{ActionDecl, SideEffect};
use tokio::net::UdpSocket;

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("invalid Wake-on-LAN MAC address")]
    Mac,
    #[error("invalid Wake-on-LAN destination")]
    Destination,
    #[error("could not send Wake-on-LAN packet")]
    Network,
}

#[derive(JsonSchema)]
#[schemars(deny_unknown_fields)]
struct Wake {
    #[schemars(rename = "member")]
    _member: String,
}

pub fn action() -> ActionDecl {
    ActionDecl {
        id: "wake".into(),
        title: "Wake machine".into(),
        description: None,
        params_schema: schema_for!(Wake).to_value(),
        side_effect: SideEffect::Network,
    }
}

fn parse_mac(mac: &str) -> Result<[u8; 6], Error> {
    let separator = if mac.contains(':') { ':' } else { '-' };
    let mut fields = mac.split(separator);
    let mut bytes = [0; 6];
    for byte in &mut bytes {
        let pair = fields.next().ok_or(Error::Mac)?;
        if pair.len() != 2 || !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Mac);
        }
        *byte = u8::from_str_radix(pair, 16).map_err(|_| Error::Mac)?;
    }
    if fields.next().is_some() {
        return Err(Error::Mac);
    }
    Ok(bytes)
}

/// Send one magic packet. UDP success does not confirm the remote machine woke up.
pub async fn wake(mac: &str, destination: SocketAddrV4) -> Result<(), Error> {
    let address = parse_mac(mac)?;
    if destination.port() == 0 || destination.ip().is_unspecified() {
        return Err(Error::Destination);
    }
    let mut blocks = [address; 17];
    blocks[0] = [0xff; 6];
    let packet = blocks.as_flattened();
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .map_err(|_| Error::Network)?;
    socket.set_broadcast(true).map_err(|_| Error::Network)?;
    let sent = socket
        .send_to(packet, destination)
        .await
        .map_err(|_| Error::Network)?;
    if sent != packet.len() {
        return Err(Error::Network);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::net::UdpSocket;
    use tokio::time::{Duration, timeout};

    #[test]
    fn schema_requires_only_a_member() {
        let decl = action();
        assert_eq!(decl.id, "wake");
        assert_eq!(decl.side_effect, SideEffect::Network);
        let schema = decl.params_schema;
        assert_eq!(schema["required"], json!(["member"]));
        assert_eq!(schema["properties"], json!({"member":{"type":"string"}}));
        assert_eq!(schema["additionalProperties"], false);
    }

    #[tokio::test]
    async fn sends_exact_magic_packet_over_udp() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let destination = SocketAddrV4::new(
            std::net::Ipv4Addr::LOCALHOST,
            socket.local_addr().unwrap().port(),
        );
        for mac in ["02:aB:00:cd:EF:42", "02-AB-00-CD-EF-42"] {
            wake(mac, destination).await.unwrap();
            let mut bytes = [0; 128];
            let len = timeout(Duration::from_secs(1), socket.recv(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(len, 102);
            assert_eq!(bytes[..6], [0xff; 6]);
            assert_eq!(
                bytes[6..len],
                [0x02, 0xab, 0x00, 0xcd, 0xef, 0x42].repeat(16)
            );
        }
    }

    #[tokio::test]
    async fn rejects_invalid_mac_and_unusable_destination() {
        let destination = "127.0.0.1:9".parse().unwrap();
        for mac in [
            "00:11:22:33:44",
            "00:11:22:33:44:55:66",
            "00:11:22:33:44:5",
            "00-11:22:33:44:55",
            "00:11:22:33:44:zz",
            "00:11:22:33:44:+5",
        ] {
            assert_eq!(wake(mac, destination).await, Err(Error::Mac));
        }
        for addr in ["127.0.0.1:0", "0.0.0.0:9"] {
            assert_eq!(
                wake("00:11:22:33:44:55", addr.parse().unwrap()).await,
                Err(Error::Destination)
            );
        }
    }
}
