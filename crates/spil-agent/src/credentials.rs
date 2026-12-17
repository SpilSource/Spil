#[cfg(windows)]
mod protection;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 64 * 1024;

fn filename(machine: &str) -> String {
    let extension = if cfg!(windows) { "dpapi" } else { "json" };
    format!("agent-{machine}.{extension}")
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Credentials {
    pub machine: String,
    pub hub: String,
    pub fingerprint: String,
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

impl Credentials {
    pub(crate) fn save(&self, data: &Path) -> Result<()> {
        let dir = data.join("credentials");
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.recursive(true).create(&dir)?;
        check_private(&dir, true)?;
        let bytes = serde_json::to_vec(self)?;
        #[cfg(windows)]
        let bytes = protection::protect(&bytes)?;
        ensure!(bytes.len() <= MAX_BYTES, "oversized credentials");
        let mut file = NamedTempFile::new_in(&dir)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(dir.join(filename(&self.machine)))?;
        #[cfg(unix)]
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub(crate) fn load(data: &Path, machine: &str) -> Result<Self> {
        let dir = data.join("credentials");
        check_private(&dir, true)?;
        let path = dir.join(filename(machine));
        check_private(&path, false)?;
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_BYTES, "oversized credentials");
        #[cfg(windows)]
        let bytes = protection::unprotect(&bytes)?;
        let stored: Self =
            serde_json::from_slice(&bytes).map_err(|_| anyhow!("invalid credentials"))?;
        ensure!(
            stored.machine == machine,
            "credentials belong to another machine"
        );
        Ok(stored)
    }
}

fn check_private(path: &Path, directory: bool) -> Result<()> {
    let meta = path.symlink_metadata()?;
    ensure!(
        if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        },
        "invalid credential path"
    );
    #[cfg(unix)]
    ensure!(
        meta.permissions().mode() & 0o077 == 0,
        "credentials must be private"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn replacement_is_atomic_private_and_bound_to_the_machine() -> Result<()> {
        let data = tempfile::tempdir()?;
        let mut credentials = Credentials {
            machine: "desk".into(),
            hub: "[::1]:7420".into(),
            fingerprint: "a".repeat(64),
            cert: vec![1],
            key: vec![2],
        };
        assert!(credentials.save(data.path()).is_ok());
        let dir = data.path().join("credentials");
        let path = dir.join(filename("desk"));
        #[cfg(unix)]
        let old = fs::File::open(&path)?;
        #[cfg(windows)]
        assert!(serde_json::from_slice::<Credentials>(&fs::read(&path)?).is_err());
        credentials.cert = vec![3];
        credentials.key = vec![4];
        credentials.save(data.path())?;
        assert_eq!(fs::read_dir(&dir)?.count(), 1);
        #[cfg(unix)]
        assert_eq!(serde_json::from_reader::<_, Credentials>(old)?.key, [2]);
        let current = Credentials::load(data.path(), "desk")?;
        assert_eq!(current.cert, [3]);
        assert_eq!(current.key, [4]);
        assert_eq!(current.hub, credentials.hub);
        assert_eq!(current.fingerprint, credentials.fingerprint);
        fs::rename(&path, dir.join(filename("other")))?;
        assert!(Credentials::load(data.path(), "other").is_err());
        fs::rename(dir.join(filename("other")), &path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&dir)?.permissions().mode() & 0o777, 0o700);
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
            assert!(Credentials::load(data.path(), "desk").is_err());
        }
        Ok(())
    }
}
