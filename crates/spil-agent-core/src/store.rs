use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;

use tempfile::NamedTempFile;

use super::AgentError;

const MAX_APPROVALS: usize = 256;

pub(super) struct Store {
    directory: PathBuf,
    approved: BTreeSet<String>,
}

impl Store {
    pub(super) fn open(directory: PathBuf) -> Result<Self, AgentError> {
        let approved: BTreeSet<String> = match File::open(directory.join("approvals.json")) {
            Ok(file) => {
                if file.metadata().map_err(|_| AgentError::Policy)?.len() > 32768 {
                    return Err(AgentError::Policy);
                }
                serde_json::from_reader(file.take(32769)).map_err(|_| AgentError::Policy)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
            Err(_) => return Err(AgentError::Policy),
        };
        if approved.len() > MAX_APPROVALS
            || approved.iter().any(|digest| {
                digest.len() != 64
                    || !digest
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
        {
            return Err(AgentError::Policy);
        }
        Ok(Self {
            directory,
            approved,
        })
    }

    pub(super) fn contains(&self, digest: &str) -> bool {
        self.approved.contains(digest)
    }

    pub(super) fn approve(&mut self, digest: String) -> Result<(), AgentError> {
        if self.approved.len() >= MAX_APPROVALS {
            return Err(AgentError::Policy);
        }
        let mut next = self.approved.clone();
        next.insert(digest);
        self.write(&next).map_err(|_| AgentError::Policy)?;
        self.approved = next;
        Ok(())
    }

    pub(super) fn revoke(&mut self) -> Result<(), AgentError> {
        // Even a read-only filesystem must not keep approvals live in this process.
        self.approved.clear();
        self.write(&self.approved).map_err(|_| AgentError::Policy)
    }

    fn write(&self, values: &BTreeSet<String>) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        let mut file = NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(&mut file, values)?;
        file.as_file().sync_all()?;
        file.persist(self.directory.join("approvals.json"))?;
        Ok(())
    }
}
