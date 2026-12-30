use super::{
    MIB, Result,
    SourceError::{Limit, Transport},
    reference::Reference,
    wire,
};
use git2::Oid;
use std::{net::SocketAddr, process::Stdio};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BODY: usize = 32 * MIB;

pub(super) async fn download(remote: &Reference<'_>) -> Result<(Oid, Vec<u8>)> {
    let addresses = tokio::net::lookup_host((remote.host, remote.port))
        .await?
        .collect::<Vec<_>>();
    spil_fetch::check_public(&addresses).map_err(|_| Transport)?;
    let addr = *addresses.first().ok_or(Transport)?;
    match remote.user {
        None => https(remote, addr).await,
        Some(user) => ssh(remote, addr, user).await,
    }
}

async fn bytes(request: reqwest::RequestBuilder, bound: usize) -> Result<Vec<u8>> {
    let mut response = request.send().await.map_err(|_| Transport)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(Transport);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Transport)? {
        if chunk.len() > bound - body.len() {
            return Err(Limit);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn https(remote: &Reference<'_>, addr: SocketAddr) -> Result<(Oid, Vec<u8>)> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .resolve(remote.host, addr)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .build()
        .map_err(|_| Transport)?;
    let base = format!("https://{}:{}{}", remote.host, remote.port, remote.path);
    let refs = bytes(
        client.get(format!("{base}/info/refs?service=git-upload-pack")),
        4 * MIB,
    )
    .await?;
    let refs = refs
        .strip_prefix(b"001e# service=git-upload-pack\n0000")
        .ok_or(Transport)?;
    let id = wire::select(refs, remote.revision).await?;
    let request = client
        .post(format!("{base}/git-upload-pack"))
        .header("Content-Type", "application/x-git-upload-pack-request")
        .header("Accept", "application/x-git-upload-pack-result")
        .body(wire::request(id));
    Ok((id, bytes(request, BODY).await?))
}

async fn ssh(remote: &Reference<'_>, addr: SocketAddr, user: &str) -> Result<(Oid, Vec<u8>)> {
    // Only the validated repository path enters the fixed remote command.
    // Ignore host-side configuration, including proxies and local commands.
    let mut child = tokio::process::Command::new("ssh")
        .args([
            "-T",
            "-F",
            "none",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oClearAllForwardings=yes",
            "-oForwardAgent=no",
            "-oUpdateHostKeys=no",
        ])
        .arg(format!("-oHostKeyAlias={}", remote.host))
        .arg("-p")
        .arg(remote.port.to_string())
        .arg("-l")
        .arg(user)
        .arg(addr.ip().to_string())
        .arg(format!("git-upload-pack '{}'", remote.path))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut output = child.stdout.take().ok_or(Transport)?;
    let id = wire::select(&mut output, remote.revision).await?;
    let mut input = child.stdin.take().ok_or(Transport)?;
    input.write_all(wire::request(id).as_bytes()).await?;
    drop(input);
    let mut body = Vec::new();
    output.take(BODY as u64 + 1).read_to_end(&mut body).await?;
    if body.len() > BODY {
        return Err(Limit);
    }
    if !child.wait().await?.success() {
        return Err(Transport);
    }
    Ok((id, body))
}
