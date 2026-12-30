//! Hub-side asset downloads under an administrator's host policy.
//!
//! ```
//! use spil_fetch::{Fetcher, Policy};
//! let policy: Policy = serde_json::from_str(r#"{
//!   "approved_hosts": ["cdn.example.com", "homeassistant.local"],
//!   "allow_lan_hosts": [
//!     {"host":"homeassistant.local","scheme":"http","port":8123,"cidr":"192.168.1.0/24"}
//!   ]
//! }"#)?;
//! let fetcher = Fetcher::new(policy)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod policy;
mod transport;

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use spil_model::asset::AssetUrl;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};
use tokio::time::timeout;
use url::{Host, Position, Url};

use transport::Hop;

pub use policy::{LanHost, Policy, Scheme};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ErrorKind {
    #[error("invalid asset fetch policy")]
    InvalidPolicy,
    #[error("asset host requires approval: {0}")]
    Unapproved(String),
    #[error("destination is not permitted by the asset fetch policy")]
    Forbidden,
    #[error("blocked asset address: {0}")]
    Blocked(std::net::IpAddr),
    #[error("asset host resolution failed")]
    Dns,
    #[error("cannot determine local interface addresses")]
    Interfaces,
    #[error("asset request timed out")]
    Timeout,
    #[error("asset request failed")]
    Transport,
    #[error("invalid or unsafe asset redirect")]
    Redirect,
    #[error("too many asset redirects")]
    TooManyRedirects,
    #[error("unexpected HTTP status {0}")]
    Status(u16),
    #[error("asset exceeds {0} bytes")]
    TooLarge(usize),
    #[error("encoded asset responses are not allowed")]
    Encoding,
    #[error("invalid asset validator")]
    Validator,
    #[error("sensitive query parameter in asset URL")]
    SensitiveQuery,
    #[error("asset download too slow")]
    Slow,
}

#[derive(Debug, thiserror::Error)]
#[error("{kind}")]
pub struct Error {
    pub kind: ErrorKind,
    trace: Vec<String>,
}

impl Error {
    pub fn trace(&self) -> &[String] {
        &self.trace
    }
}

pub struct Download {
    /// `None` only for a conditional request answered with HTTP 304.
    pub bytes: Option<Vec<u8>>,
    pub etag: Option<String>,
    /// Normalized hops (without queries), DNS answers, peer, status and outcome.
    pub trace: Vec<String>,
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("size", &self.bytes.as_ref().map(Vec::len))
            .field("trace", &self.trace)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Fetcher {
    policy: Policy,
    own: HashSet<IpAddr>,
}

impl Fetcher {
    pub fn new(policy: Policy) -> Result<Self, Error> {
        let own = policy
            .validate()
            .and_then(|()| local_addresses())
            .map_err(|kind| Error {
                kind,
                trace: Vec::new(),
            })?;
        Ok(Self { policy, own })
    }

    /// Apply `limit` in bytes (up to 10 MiB). The caller validates content and
    /// persists the trace together with the actor, source and integrity result.
    pub async fn fetch(
        &self,
        url: &AssetUrl,
        limit: usize,
        etag: Option<&str>,
    ) -> Result<Download, Error> {
        let mut trace = Vec::new();
        let run = self.download(url, limit.min(10 * 1024 * 1024), etag, &mut trace);
        match timeout(Duration::from_secs(30), run)
            .await
            .unwrap_or(Err(ErrorKind::Timeout))
        {
            Ok((bytes, etag)) => {
                trace.push(match &bytes {
                    Some(body) => format!("downloaded {} bytes", body.len()),
                    None => "not modified".into(),
                });
                Ok(Download { bytes, etag, trace })
            }
            Err(kind) => {
                trace.push(format!("failed: {kind}"));
                Err(Error { kind, trace })
            }
        }
    }

    async fn download(
        &self,
        source: &AssetUrl,
        limit: usize,
        etag: Option<&str>,
        trace: &mut Vec<String>,
    ) -> Result<(Option<Vec<u8>>, Option<String>), ErrorKind> {
        let mut url = Url::parse(source.as_str()).map_err(|_| ErrorKind::Forbidden)?;
        let mut remaining = self.policy.max_redirects;
        let mut same_origin = true;
        loop {
            trace.push(format!("GET {}", audit_url(&url)));
            let target = self.policy.target(&url)?;
            if sensitive_query(&url) {
                return Err(ErrorKind::SensitiveQuery);
            }
            if etag.is_some_and(|tag| !transport::valid_etag(tag)) {
                return Err(ErrorKind::Validator);
            }
            let host = url.host_str().ok_or(ErrorKind::Forbidden)?;
            let _permits = acquire(host).await?;
            let addresses = resolve(&url).await?;
            trace.push(format!("resolved {host}: {addresses:?}"));
            target.check(&addresses, &self.own)?;
            // Interface addresses may have changed since hub startup.
            let current = tokio::task::spawn_blocking(local_addresses)
                .await
                .map_err(|_| ErrorKind::Interfaces)??;
            target.check(&addresses, &current)?;
            let validator = etag.filter(|_| same_origin);
            match transport::request(
                &url,
                &addresses,
                limit,
                validator,
                target.certificate_pin(),
                trace,
            )
            .await?
            {
                Hop::Body(bytes, tag) => return Ok((bytes, tag.filter(|_| same_origin))),
                Hop::Redirect(next) => {
                    trace.push(format!("redirect to {}", audit_url(&next)));
                    same_origin &= redirect(&url, &next, remaining)?;
                    remaining -= 1;
                    url = next;
                }
            }
        }
    }
}

fn audit_url(url: &Url) -> String {
    format!(
        "{}://{}",
        url.scheme(),
        &url[Position::BeforeHost..Position::AfterPath]
    )
}

/// Validate a complete DNS answer before pinning another public-only transport.
pub fn check_public(addresses: &[SocketAddr]) -> Result<(), ErrorKind> {
    policy::Target::Public.check(addresses, &local_addresses()?)
}

fn local_addresses() -> Result<HashSet<IpAddr>, ErrorKind> {
    let mut own = HashSet::new();
    for nic in if_addrs::get_if_addrs().map_err(|_| ErrorKind::Interfaces)? {
        own.insert(nic.ip().to_canonical());
        if let if_addrs::IfAddr::V4(v4) = nic.addr
            && let Some(ip) = v4.broadcast
        {
            own.insert(ip.into());
        }
    }
    if own.is_empty() {
        return Err(ErrorKind::Interfaces);
    }
    Ok(own)
}

fn sensitive_query(url: &Url) -> bool {
    url.query_pairs().any(|(key, _)| {
        let key = key.to_ascii_lowercase().replace(['-', '_'], "");
        matches!(
            key.as_str(),
            "key" | "sig" | "auth" | "authorization" | "bearer" | "passwd"
        ) || [
            "token",
            "apikey",
            "signature",
            "password",
            "secret",
            "credential",
        ]
        .iter()
        .any(|suffix| key.ends_with(suffix))
    })
}

fn redirect(url: &Url, next: &Url, remaining: u8) -> Result<bool, ErrorKind> {
    if remaining == 0 {
        return Err(ErrorKind::TooManyRedirects);
    }
    if url.scheme() == "https" && next.scheme() == "http" {
        return Err(ErrorKind::Redirect);
    }
    Ok(url.origin() == next.origin())
}

async fn resolve(url: &Url) -> Result<Vec<SocketAddr>, ErrorKind> {
    let port = url.port_or_known_default().ok_or(ErrorKind::Forbidden)?;
    match url.host().ok_or(ErrorKind::Forbidden)? {
        Host::Ipv4(ip) => Ok(vec![SocketAddr::new(ip.into(), port)]),
        Host::Ipv6(ip) => Ok(vec![SocketAddr::new(ip.into(), port)]),
        Host::Domain(host) => {
            let lookup = tokio::net::lookup_host((host, port));
            let answers = timeout(Duration::from_secs(5), lookup)
                .await
                .map_err(|_| ErrorKind::Timeout)?
                .map_err(|_| ErrorKind::Dns)?;
            let addresses: Vec<_> = answers.take(65).collect();
            if addresses.len() > 64 {
                return Err(ErrorKind::Dns);
            }
            Ok(addresses)
        }
    }
}

// Shared across all fetchers. Hold permits for one hop only, so redirects
// cannot deadlock when two hosts redirect to one another.
async fn acquire(
    host: &str,
) -> Result<(OwnedSemaphorePermit, SemaphorePermit<'static>), ErrorKind> {
    static GLOBAL: Semaphore = Semaphore::const_new(4);
    static HOSTS: LazyLock<Mutex<HashMap<String, Weak<Semaphore>>>> = LazyLock::new(Mutex::default);
    let slot = {
        let mut hosts = HOSTS.lock().map_err(|_| ErrorKind::Transport)?;
        hosts.retain(|_, slot| slot.strong_count() > 0);
        if let Some(slot) = hosts.get(host).and_then(Weak::upgrade) {
            slot
        } else {
            let slot = Arc::new(Semaphore::new(1));
            hosts.insert(host.into(), Arc::downgrade(&slot));
            slot
        }
    };
    let local = slot
        .acquire_owned()
        .await
        .map_err(|_| ErrorKind::Transport)?;
    let global = GLOBAL.acquire().await.map_err(|_| ErrorKind::Transport)?;
    Ok((local, global))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Paused time can expire a waiter immediately while a real-time test
    // running on another thread still holds one of the process-wide slots.
    static SLOTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test(start_paused = true)]
    async fn concurrent_requests_share_global_and_host_slots() {
        use std::time::Duration;
        use tokio::time::timeout;
        let _slots = SLOTS.lock().await;
        let short = Duration::from_millis(100);
        let first = acquire("one.invalid").await.unwrap();
        let client = Fetcher::new(Policy {
            approved_hosts: vec!["one.invalid".into()],
            ..Policy::default()
        })
        .unwrap();
        let url = "https://one.invalid/?q=private".parse().unwrap();
        let start = tokio::time::Instant::now();
        let error = client.fetch(&url, 1024, None).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Timeout);
        assert_eq!(start.elapsed(), Duration::from_secs(30));
        assert!(!format!("{error} {error:?}").contains("private"));
        let _two = acquire("two").await.unwrap();
        let _three = acquire("three").await.unwrap();
        let _four = acquire("four").await.unwrap();
        assert!(timeout(short, acquire("five")).await.is_err());
        drop(first);
        assert!(
            timeout(short, acquire("one.invalid"))
                .await
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn new_checks_policy_and_collects_interface_addresses() {
        assert!(
            Fetcher::new(Policy {
                max_redirects: 4,
                ..Policy::default()
            })
            .is_err()
        );
        let fetcher = Fetcher::new(Policy::default()).unwrap();
        let interfaces = if_addrs::get_if_addrs().unwrap();
        assert!(!interfaces.is_empty());
        for nic in interfaces {
            assert!(fetcher.own.contains(&nic.ip().to_canonical()));
        }
    }

    #[tokio::test]
    async fn denial_names_host_and_redacts_query_in_audit() {
        let client = Fetcher::new(Policy::default()).unwrap();
        let url = "https://Unapproved.invalid/a/../i?q=private"
            .parse()
            .unwrap();
        let err = client.fetch(&url, 1024, None).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Unapproved("unapproved.invalid".into()));
        assert!(
            err.trace()
                .join(" ")
                .contains("https://unapproved.invalid/i")
        );
        assert!(err.trace().join(" ").contains("approval"));
        assert!(!format!("{err} {err:?}").contains("private"));
    }

    #[test]
    fn diagnostics_exclude_credentials_queries_and_server_echoes() {
        let url =
            Url::parse("https://user:password@cdn.example:8443/icon?q=private#fragment").unwrap();
        assert_eq!(audit_url(&url), "https://cdn.example:8443/icon");
        let download = Download {
            bytes: Some(vec![1, 2, 3]),
            etag: Some("\"private\"".into()),
            trace: vec![audit_url(&url)],
        };
        assert!(!format!("{download:?}").contains("private"));
    }

    #[tokio::test]
    async fn malicious_literals_queries_and_validators_never_dial() {
        let _slots = SLOTS.lock().await;
        for raw in [
            "https://2130706433/",
            "https://[::1]/",
            "https://[::ffff:169.254.169.254]/",
        ] {
            let url: AssetUrl = raw.parse().unwrap();
            let client = Fetcher::new(Policy {
                approved_hosts: vec![url.host().into()],
                ..Policy::default()
            })
            .unwrap();
            let err = client.fetch(&url, 1024, None).await.unwrap_err();
            assert!(matches!(err.kind, ErrorKind::Blocked(_)), "{err:?}");
            assert!(err.trace().iter().any(|entry| entry.contains("resolved")));
        }
        let client = Fetcher::new(Policy {
            approved_hosts: vec!["cdn.invalid".into()],
            ..Policy::default()
        })
        .unwrap();
        for key in [
            "token",
            "access%5ftoken",
            "API-key",
            "X-Amz-Signature",
            "password",
        ] {
            let url = format!("https://cdn.invalid/?{key}=private")
                .parse()
                .unwrap();
            let err = client.fetch(&url, 1024, None).await.unwrap_err();
            assert_eq!(err.kind, ErrorKind::SensitiveQuery);
            assert!(!format!("{err:?}").contains("private"));
        }
        let url = "https://cdn.invalid/".parse().unwrap();
        assert_eq!(
            client.fetch(&url, 1024, Some("*")).await.unwrap_err().kind,
            ErrorKind::Validator
        );
    }

    #[test]
    fn redirects_bound_hops_and_scope_validators_to_same_origin() {
        let url = Url::parse("https://cdn.example/a").unwrap();
        for (next, count, expected) in [
            ("/b", 1, Ok(true)),
            ("https://cdn.example:8443/b", 1, Ok(false)),
            ("https://other.example/b", 1, Ok(false)),
            ("http://ha.local:8123/", 1, Err(ErrorKind::Redirect)),
            ("/b", 0, Err(ErrorKind::TooManyRedirects)),
        ] {
            assert_eq!(redirect(&url, &url.join(next).unwrap(), count), expected);
        }
    }
}
