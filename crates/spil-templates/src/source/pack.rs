use super::{
    MIB, Result, Source,
    SourceError::{self, InvalidObject, Limit},
    tree,
};
use git2::{Oid, Repository, RepositoryInitOptions};
use std::io::{Read, Write};

fn byte(input: &mut &[u8]) -> Result<u8> {
    let (b, rest) = input.split_first().ok_or(InvalidObject)?;
    *input = rest;
    Ok(*b)
}

fn size(input: &mut &[u8], mut n: usize, mut shift: u32) -> Result<usize> {
    loop {
        if shift > 25 {
            return Err(Limit);
        }
        let b = byte(input)?;
        n |= usize::from(b & 127) << shift;
        if b & 128 == 0 {
            return Ok(n);
        }
        shift += 7;
    }
}

// Bound both the inflated instruction stream and each delta result before
// libgit2 indexes the pack. Tree-level limits alone are too late.
fn preflight(bytes: &[u8]) -> Result<()> {
    if bytes.len() > 32 * MIB {
        return Err(Limit);
    }
    if !bytes.starts_with(b"PACK\0\0\0\x02") {
        return Err(InvalidObject);
    }
    let count = u32::from_be_bytes(
        bytes
            .get(8..12)
            .ok_or(InvalidObject)?
            .try_into()
            .map_err(|_| InvalidObject)?,
    );
    if count > 32768 {
        return Err(Limit);
    }
    let mut remaining = 128 * MIB;
    let mut input = &bytes[12..];
    let mut inflated = Vec::new();
    for _ in 0..count {
        let first = byte(&mut input)?;
        let kind = (first >> 4) & 7;
        let mut length = usize::from(first & 15);
        if first & 128 != 0 {
            length = size(&mut input, length, 4)?
        }
        if length > 16 * MIB {
            return Err(Limit);
        }
        remaining = remaining.checked_sub(length).ok_or(Limit)?;
        match kind {
            1..=4 => {}
            6 => {
                size(&mut input, 0, 0)?;
            }
            7 => input = input.get(20..).ok_or(InvalidObject)?,
            _ => return Err(InvalidObject),
        }
        inflated.clear();
        flate2::bufread::ZlibDecoder::new(&mut input)
            .take(length as u64 + 1)
            .read_to_end(&mut inflated)
            .map_err(|_| InvalidObject)?;
        if inflated.len() != length {
            return Err(InvalidObject);
        }
        if kind >= 6 {
            let mut delta = &inflated[..];
            let base = size(&mut delta, 0, 0)?;
            let result = size(&mut delta, 0, 0)?;
            if base > 16 * MIB || result > 16 * MIB {
                return Err(Limit);
            }
            remaining = remaining.checked_sub(result).ok_or(Limit)?;
        }
    }
    if input.len() != 20 {
        return Err(InvalidObject);
    }
    Ok(())
}

pub(super) fn read(bytes: &[u8], id: Oid, subpath: Option<&str>) -> Result<Source> {
    preflight(bytes)?;
    let tmp = tempfile::tempdir().map_err(|_| SourceError::Storage)?;
    let repo = Repository::init_opts(
        tmp.path(),
        RepositoryInitOptions::new()
            .bare(true)
            .external_template(false),
    )?;
    let odb = repo.odb()?;
    let mut writer = odb.packwriter()?;
    writer.write_all(bytes).map_err(|_| InvalidObject)?;
    writer.commit()?;
    tree::read(&repo, id, subpath)
}
