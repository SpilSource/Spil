//! The small stateless subset of Git upload-pack v0 shared by HTTPS and SSH.
use super::{
    MIB, Result,
    SourceError::{self, Transport},
};
use git2::Oid;
use tokio::io::{AsyncRead, AsyncReadExt};

fn length(bytes: &[u8]) -> Result<usize> {
    let n = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| usize::from_str_radix(s, 16).ok())
        .ok_or(Transport)?;
    if matches!(n, 0 | 4..=65520) {
        Ok(n)
    } else {
        Err(Transport)
    }
}

pub(super) async fn select(
    mut reader: impl AsyncRead + Unpin,
    revision: Option<&str>,
) -> Result<Oid> {
    let pin = revision
        .filter(|s| s.len() == 40)
        .and_then(|s| Oid::from_str(s).ok());
    let mut budget = 4 * MIB;
    let mut chosen = None;
    let mut header = [0; 4];
    loop {
        reader.read_exact(&mut header).await?;
        let n = length(&header)?;
        if n == 0 {
            break;
        }
        budget = budget.checked_sub(n).ok_or(SourceError::Limit)?;
        let mut line = vec![0; n - 4];
        reader.read_exact(&mut line).await?;
        let Some((id, name)) = std::str::from_utf8(&line)
            .ok()
            .and_then(|s| s.split_once(' '))
        else {
            continue;
        };
        let name = name
            .split('\0')
            .next()
            .unwrap_or_default()
            .trim_end_matches('\n');
        let matches = match revision {
            None => name == "HEAD",
            Some(r) => {
                name.strip_prefix("refs/heads/") == Some(r)
                    || name.strip_prefix("refs/tags/") == Some(r)
            }
        };
        if matches && pin.is_none() {
            if chosen.is_some() {
                return Err(SourceError::AmbiguousRevision);
            }
            if id.len() != 40 {
                return Err(Transport);
            }
            chosen = Some(Oid::from_str(id)?);
        }
    }
    pin.or(chosen).ok_or(SourceError::MissingRevision)
}

pub(super) fn request(id: Oid) -> String {
    let want = format!("want {id} no-progress ofs-delta\n");
    format!("{:04x}{want}000ddeepen 1\n00000009done\n", want.len() + 4)
}

pub(super) fn response(mut data: &[u8]) -> Result<&[u8]> {
    // With no side-band requested, the pack starts immediately after NAK.
    loop {
        let n = length(data.get(..4).ok_or(Transport)?)?;
        if n == 0 {
            data = &data[4..];
            continue;
        }
        let line = data.get(4..n).ok_or(Transport)?;
        data = &data[n..];
        if line == b"NAK\n" && data.starts_with(b"PACK") {
            return Ok(data);
        }
        if !line.starts_with(b"shallow ") {
            return Err(Transport);
        }
    }
}
