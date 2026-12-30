use super::{Result, SourceError::InvalidReference};

pub(super) struct Reference<'a> {
    pub(super) host: &'a str,
    pub(super) port: u16,
    pub(super) user: Option<&'a str>,
    pub(super) path: String,
    pub(super) revision: Option<&'a str>,
    pub(super) subpath: Option<&'a str>,
}

pub(super) fn component(s: &str) -> bool {
    (1..=255).contains(&s.len())
        && !s.starts_with(['.', '-'])
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.+".contains(&c))
}

fn path(s: &str) -> bool {
    s.split('/').count() <= 16 && s.split('/').all(component)
}

fn dns_name(host: &str) -> bool {
    host.len() <= 253
        && host.rsplit_once('.').is_some_and(|(_, tld)| {
            tld.bytes().any(|b| b.is_ascii_alphabetic())
                && !["local", "localhost", "internal", "lan"]
                    .contains(&tld.to_ascii_lowercase().as_str())
        })
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn split(input: &str, delimiter: char) -> (&str, Option<&str>) {
    input
        .split_once(delimiter)
        .map_or((input, None), |(a, b)| (a, Some(b)))
}

// Validate the original spelling, before any URL library can normalize dot
// segments, escapes or backslashes. Only SCP-style SSH has a relative path.
pub(super) fn parse(input: &str) -> Result<Reference<'_>> {
    if input.len() > 2048 {
        return Err(InvalidReference);
    }
    let (base, subpath) = split(input, '#');
    let github = base.starts_with("github:");
    let (user, authority, raw, relative) = if let Some(raw) = base.strip_prefix("github:") {
        (None, "github.com", raw, false)
    } else if let Some(url) = base.strip_prefix("https://") {
        let (host, raw) = url.split_once('/').ok_or(InvalidReference)?;
        (None, host, raw, false)
    } else if let Some(url) = base.strip_prefix("ssh://") {
        let (authority, raw) = url.split_once('/').ok_or(InvalidReference)?;
        let (user, host) = authority.split_once('@').unwrap_or(("git", authority));
        (Some(user), host, raw, false)
    } else {
        let (authority, raw) = base.split_once(':').ok_or(InvalidReference)?;
        let (user, host) = authority.split_once('@').ok_or(InvalidReference)?;
        (Some(user), host, raw, true)
    };
    let (host, port) = split(authority, ':');
    let port = match port {
        None if user.is_some() => 22,
        None => 443,
        Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse().map_err(|_| InvalidReference)?
        }
        _ => return Err(InvalidReference),
    };
    let (repo, revision) = split(raw, '@');
    if port == 0
        || !dns_name(host)
        || user.is_some_and(|s| !component(s))
        || !path(repo)
        || (github && repo.split('/').count() != 2)
        || subpath.is_some_and(|s| !path(s))
        || revision.is_some_and(|s| {
            !path(s) || s.starts_with("refs/") || s.split('/').any(|part| part.ends_with(".lock"))
        })
    {
        return Err(InvalidReference);
    }
    let mut path = if relative {
        repo.to_owned()
    } else {
        format!("/{repo}")
    };
    if github && !path.ends_with(".git") {
        path.push_str(".git");
    }
    Ok(Reference {
        host,
        port,
        user,
        path,
        revision,
        subpath,
    })
}
