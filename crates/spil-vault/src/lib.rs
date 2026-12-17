//! Hub-local passkeys and encrypted secrets.

mod keyfile;
mod passkeys;
mod vault;

pub use passkeys::Passkeys;
pub use vault::Vault;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("passkeys require an HTTPS DNS origin")]
    Origin,
    #[error("passkey ceremony rejected")]
    Passkey,
    #[error("too many pending passkey challenges")]
    Busy,
    #[error("vault storage unavailable")]
    Storage,
    #[error("vault key missing, insecure, or invalid")]
    Key,
    #[error("secret encryption or authentication failed")]
    Cipher,
}

impl From<sqlx::Error> for Error {
    fn from(_: sqlx::Error) -> Self {
        Self::Storage
    }
}
