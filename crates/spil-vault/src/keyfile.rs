use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305};

use crate::Error;

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Key
    }
}

pub(super) fn load(dir: &Path, allow_create: bool) -> Result<XChaCha20Poly1305, Error> {
    if allow_create {
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.recursive(true).create(dir)?;
    }
    let parent = fs::symlink_metadata(dir)?;
    if !parent.is_dir() {
        return Err(Error::Key);
    }
    #[cfg(unix)]
    if parent.mode() & 0o022 != 0 {
        return Err(Error::Key);
    }
    let path = dir.join("vault.key");
    let key = match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => {
            let file = File::open(&path)?;
            #[cfg(unix)]
            {
                let opened = file.metadata()?;
                if opened.ino() != meta.ino()
                    || opened.dev() != meta.dev()
                    || opened.mode() & 0o077 != 0
                    || opened.nlink() != 1
                    || opened.uid() != parent.uid()
                {
                    return Err(Error::Key);
                }
            }
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes)?;
            if bytes.is_empty() || bytes.len() > 4096 {
                return Err(Error::Key);
            }
            #[cfg(windows)]
            let bytes = dpapi(&bytes, false)?;
            Key::try_from(bytes.as_slice()).map_err(|_| Error::Key)?
        }
        Err(e) if allow_create && e.kind() == ErrorKind::NotFound => {
            let mut key = Key::default();
            getrandom::fill(&mut key).map_err(|_| Error::Key)?;
            #[cfg(windows)]
            let bytes = dpapi(&key, true)?;
            #[cfg(unix)]
            let bytes = &key;
            let mut options = OpenOptions::new();
            #[cfg(unix)]
            options.mode(0o600);
            let mut file = options.write(true).create_new(true).open(&path)?;
            file.write_all(bytes.as_slice())?;
            file.sync_all()?;
            #[cfg(unix)]
            File::open(dir)?.sync_all()?;
            key
        }
        _ => return Err(Error::Key),
    };
    Ok(XChaCha20Poly1305::new(&key))
}

/// Windows DPAPI defaults to the current user, even in a shared data directory.
#[cfg(windows)]
#[allow(unsafe_code)]
fn dpapi(bytes: &[u8], protect: bool) -> Result<Vec<u8>, Error> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| Error::Key)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI only reads the input slice during the call. On success
    // it returns a LocalAlloc buffer of cbData bytes, freed once after copying.
    unsafe {
        if protect {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| Error::Key)?;
        if output.pbData.is_null() {
            return Err(Error::Key);
        }
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = data.to_vec();
        data.fill(0);
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(result)
    }
}
