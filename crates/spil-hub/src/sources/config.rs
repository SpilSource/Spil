use std::{
    fs,
    io::{self, Read},
    path::Path,
};

use axum::http::StatusCode;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use spil_fetch::{Fetcher, Policy};
use spil_model::{
    asset::{AssetRef, AssetSourceKey},
    button::Button,
};
use spil_resolve::Request;
use url::{Host, Url};

use super::INTERNAL;
use crate::security::HttpResult;

const POLICY: &str = "assets-fetch.json";
const INVALID: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

pub(super) fn policy(private: &Path) -> HttpResult<Policy> {
    let path = private.join(POLICY);
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Policy::default()),
        Ok(meta) if meta.is_file() => {}
        _ => return Err(INTERNAL),
    }
    let policy: Policy =
        serde_json::from_slice(&fs::read(path).map_err(|_| INTERNAL)?).map_err(|_| INTERNAL)?;
    Fetcher::new(policy.clone()).map_err(|_| INTERNAL)?;
    Ok(policy)
}

pub(super) fn approve(policy: &mut Policy, input: &str) -> HttpResult<String> {
    let host = input.to_ascii_lowercase();
    // The local operator alone can configure literal addresses and LAN exceptions.
    if !matches!(Host::parse(&host), Ok(Host::Domain(name)) if name == host)
        || !host.contains('.')
        || [".local", ".localhost", ".lan", ".internal", ".home.arpa"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
        || !policy.allow_https_public
        || policy.allow_lan_hosts.iter().any(|rule| rule.host == host)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if !policy.approved_hosts.contains(&host) {
        policy.approved_hosts.push(host.clone());
        Fetcher::new(policy.clone()).map_err(|_| StatusCode::BAD_REQUEST)?;
    }
    Ok(host)
}

pub(super) fn save(private: &Path, policy: &Policy) -> HttpResult<()> {
    let mut temp = tempfile::NamedTempFile::new_in(private).map_err(|_| INTERNAL)?;
    serde_json::to_writer_pretty(&mut temp, policy).map_err(|_| INTERNAL)?;
    temp.as_file().sync_all().map_err(|_| INTERNAL)?;
    temp.persist(private.join(POLICY)).map_err(|_| INTERNAL)?;
    Ok(())
}

// A hint for offline plans only. The fetcher rechecks every destination
// (including DNS results and redirects) before a connection is made.
pub(super) fn approved(policy: &Policy, source: &AssetRef) -> bool {
    let AssetRef::Url { url, .. } = source else {
        return true;
    };
    let host = url.host();
    if !policy.approved_hosts.iter().any(|name| name == host) {
        return false;
    }
    let Ok(url) = Url::parse(url.as_str()) else {
        return false;
    };
    let mut lan = policy
        .allow_lan_hosts
        .iter()
        .filter(|rule| rule.host == host)
        .peekable();
    if lan.peek().is_some() {
        return lan.any(|rule| {
            let scheme = match rule.scheme {
                spil_fetch::Scheme::Https => "https",
                spil_fetch::Scheme::Http => "http",
            };
            url.scheme() == scheme && url.port_or_known_default() == Some(rule.port)
        });
    }
    policy.allow_https_public && url.scheme() == "https" && url.port() != Some(0)
}

/// Include every typed use of this key; in particular a second, unpinned
/// consumer must never cancel an author's pin on the first one.
pub(super) fn consumers(root: &Path, key: &AssetSourceKey) -> HttpResult<Vec<Request>> {
    let root = Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(|_| INVALID)?;
    let buttons = match root.open_dir_nofollow("buttons") {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(INVALID),
    };
    let mut result = Vec::new();
    let mut dirs = vec![buttons];
    let mut budget = 16 * 1024 * 1024_u64;
    while let Some(dir) = dirs.pop() {
        for entry in dir.entries().map_err(|_| INVALID)? {
            let entry = entry.map_err(|_| INVALID)?;
            let name = entry.file_name();
            let ty = entry.file_type().map_err(|_| INVALID)?;
            if ty.is_symlink() {
                return Err(INVALID);
            }
            if ty.is_dir() {
                dirs.push(dir.open_dir_nofollow(name).map_err(|_| INVALID)?);
                continue;
            }
            if !matches!(
                Path::new(&name).extension().and_then(|e| e.to_str()),
                Some("yaml" | "yml" | "json")
            ) {
                continue;
            }
            let file = dir
                .open_with(
                    name,
                    OpenOptions::new()
                        .read(true)
                        .follow(FollowSymlinks::No)
                        .nonblock(true),
                )
                .map_err(|_| INVALID)?;
            if !file.metadata().map_err(|_| INVALID)?.is_file() {
                return Err(INVALID);
            }
            let mut bytes = Vec::new();
            let count = file
                .take(budget + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| INVALID)?;
            budget = budget.checked_sub(count as u64).ok_or(INVALID)?;
            let options = serde_saphyr::options! {
                budget: serde_saphyr::budget! { max_documents: 1, max_aliases: 0 },
            };
            let button: Button =
                serde_saphyr::from_slice_with_options(&bytes, options).map_err(|_| INVALID)?;
            for request in Request::for_button(&button).map_err(|_| INVALID)? {
                if request.source.source_key().as_ref() == Some(key) && !result.contains(&request) {
                    result.push(request);
                }
            }
        }
    }
    Ok(result)
}
