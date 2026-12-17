use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, anyhow};
use spil_pki::AgentKey;
use spil_protocol::SecretString;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use super::{receive, send, tls, upgrade};
use crate::{cli::Pair, credentials::Credentials};

pub(crate) async fn pair(args: &Pair, pin: SecretString) -> Result<Credentials> {
    timeout(Duration::from_secs(20), exchange(args, pin))
        .await
        .context("pairing timed out")?
        .map_err(|_| anyhow!("pairing failed; check the hub, fingerprint, pairing window and PIN"))
}

async fn exchange(args: &Pair, pin: SecretString) -> Result<Credentials> {
    let config = spil_pki::client_config(&args.fingerprint, None)?;
    let connector = TlsConnector::from(Arc::new(config));
    let stream = tls(&args.hub, &connector).await?;
    let exporter =
        stream
            .get_ref()
            .1
            .export_keying_material([0; 32], b"EXPORTER-Spil-Pair-v1", None)?;
    let mut socket = upgrade(format!("wss://{}/pair", args.hub.address), Box::new(stream)).await?;
    let key = AgentKey::generate()?;
    let (client, offer) = spil_pair::Client::start(
        pin.expose(),
        &args.machine,
        &args.fingerprint,
        &exporter,
        key.csr()?,
    )?;
    send(&mut socket, &offer).await?;
    let (confirmation, proof) = client.respond(receive(&mut socket).await?)?;
    send(&mut socket, &proof).await?;
    let cert = confirmation.finish(receive(&mut socket).await?)?;
    let key = key.to_der();
    // Validate the granted identity before replacing any existing working credentials.
    spil_pki::client_config(&args.fingerprint, Some((&cert, &key)))?;
    Ok(Credentials {
        machine: args.machine.clone(),
        hub: args.hub.address.clone(),
        fingerprint: args.fingerprint.clone(),
        cert,
        key,
    })
}
