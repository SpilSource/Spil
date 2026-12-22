use std::net::SocketAddr;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, Response, StatusCode, header};
use spil_model::asset::AssetUrl;
use tokio::time::{Instant, timeout};
use url::Url;

use crate::ErrorKind;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Hop {
    Redirect(Url),
    Body(Option<Vec<u8>>, Option<String>),
}

struct Pins {
    host: String,
    addrs: Vec<SocketAddr>,
}

impl Resolve for Pins {
    fn resolve(&self, name: Name) -> Resolving {
        // Never fall back to the system resolver, even for an unexpected name.
        if name.as_str() != self.host {
            return Box::pin(async { Err("unexpected resolution".into()) });
        }
        let addrs: Addrs = Box::new(self.addrs.clone().into_iter());
        Box::pin(async move { Ok(addrs) })
    }
}

pub(super) fn valid_etag(tag: &str) -> bool {
    let value = tag.strip_prefix("W/").unwrap_or(tag);
    tag.len() <= 1024
        && value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| s.bytes().all(|b| matches!(b, b'!' | b'#'..=b'~')))
}

fn transport_error(error: reqwest::Error) -> ErrorKind {
    // reqwest errors may contain the full URL, including its query.
    if error.is_timeout() {
        ErrorKind::Timeout
    } else {
        ErrorKind::Transport
    }
}

pub(super) async fn request(
    url: &Url,
    addrs: &[SocketAddr],
    limit: usize,
    etag: Option<&str>,
    certificate_pin: Option<&str>,
    trace: &mut Vec<String>,
) -> Result<Hop, ErrorKind> {
    // A client per hop prevents connection reuse across DNS/policy decisions.
    let builder = Client::builder();
    let builder = if let Some(pin) = certificate_pin {
        let config = spil_pki::client_config(pin, None).map_err(|_| ErrorKind::InvalidPolicy)?;
        builder.https_only(true).tls_backend_preconfigured(config)
    } else {
        builder.tls_backend_rustls()
    };
    let client = builder
        .dns_resolver(Pins {
            host: url.host_str().ok_or(ErrorKind::Forbidden)?.into(),
            addrs: addrs.to_vec(),
        })
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .retry(reqwest::retry::never())
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .user_agent("spil-hub")
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(transport_error)?;
    let mut request = client
        .get(url.clone())
        .header(header::ACCEPT_ENCODING, "identity");
    if let Some(tag) = etag {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let response = timeout(Duration::from_secs(10), request.send())
        .await
        .map_err(|_| ErrorKind::Timeout)?
        .map_err(transport_error)?;
    let peer = response.remote_addr().ok_or(ErrorKind::Transport)?;
    let status = response.status();
    trace.push(format!("peer {peer}: HTTP {}", status.as_u16()));
    if !addrs.contains(&peer) {
        return Err(ErrorKind::Blocked(peer.ip()));
    }
    let headers = response.headers();
    let tag = headers
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|v| valid_etag(v));
    match status {
        StatusCode::NOT_MODIFIED if etag.is_some() => {
            Ok(Hop::Body(None, tag.or(etag).map(str::to_owned)))
        }
        StatusCode::OK => {
            let tag = tag.map(str::to_owned);
            let bytes = read_body(response, limit).await?;
            Ok(Hop::Body(Some(bytes), tag))
        }
        StatusCode::MOVED_PERMANENTLY
        | StatusCode::FOUND
        | StatusCode::SEE_OTHER
        | StatusCode::TEMPORARY_REDIRECT
        | StatusCode::PERMANENT_REDIRECT => {
            let mut locations = headers.get_all(header::LOCATION).iter();
            let location = locations
                .next()
                .and_then(|v| v.to_str().ok())
                .filter(|s| !s.is_empty() && s.len() <= 2048 && locations.next().is_none())
                .ok_or(ErrorKind::Redirect)?;
            let next = url.join(location).map_err(|_| ErrorKind::Redirect)?;
            next.as_str()
                .parse::<AssetUrl>()
                .map_err(|_| ErrorKind::Redirect)?;
            Ok(Hop::Redirect(next))
        }
        _ => Err(ErrorKind::Status(status.as_u16())),
    }
}

const IDLE: Duration = Duration::from_secs(5);

fn budget(elapsed: Duration, bytes: usize) -> Result<Duration, ErrorKind> {
    let deadline = IDLE.max(Duration::from_secs_f64(bytes as f64 / 8192.0));
    if elapsed >= deadline {
        return Err(ErrorKind::Slow);
    }
    Ok(IDLE.min(deadline - elapsed))
}

async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, ErrorKind> {
    if response
        .headers()
        .get_all(header::CONTENT_ENCODING)
        .iter()
        .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
    {
        return Err(ErrorKind::Encoding);
    }
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(ErrorKind::TooLarge(limit));
    }
    let start = Instant::now();
    let mut bytes = Vec::new();
    loop {
        let wait = budget(start.elapsed(), bytes.len())?;
        let chunk = timeout(wait, response.chunk())
            .await
            .map_err(|_| {
                if wait < IDLE {
                    ErrorKind::Slow
                } else {
                    ErrorKind::Timeout
                }
            })?
            .map_err(transport_error)?;
        let Some(chunk) = chunk else { return Ok(bytes) };
        if chunk.len() > limit - bytes.len() {
            return Err(ErrorKind::TooLarge(limit));
        }
        bytes.extend_from_slice(&chunk);
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
