use std::fmt;
use std::path::Path;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use spil_protocol::SecretString;
use sqlx::SqlitePool;

use crate::{Error, keyfile};

const KEY_CHECK: &[u8] = b"spil:vault:key:v1";

fn secret_context(name: &str) -> String {
    format!("spil:vault:secret:v1:{name}")
}

/// Hub-only secret storage. Names are plaintext lookup keys, contents are
/// sealed under the separate `vault.key` in the hub's private data directory.
#[derive(Clone)]
pub struct Vault {
    pool: SqlitePool,
    cipher: XChaCha20Poly1305,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault").finish_non_exhaustive()
    }
}

impl Vault {
    pub async fn open(pool: SqlitePool, dir: &Path) -> Result<Self, Error> {
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS vault_secrets (
            name TEXT PRIMARY KEY NOT NULL, sealed BLOB NOT NULL)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS vault_key_check (
            id INTEGER PRIMARY KEY CHECK (id = 1), sealed BLOB NOT NULL)",
        )
        .execute(&mut *tx)
        .await?;
        let check: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM vault_key_check WHERE id = 1")
                .fetch_optional(&mut *tx)
                .await?;
        let initialize = check.is_none();
        if initialize
            && sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM vault_secrets)")
                .fetch_one(&mut *tx)
                .await?
        {
            return Err(Error::Key);
        }
        let dir = dir.to_owned();
        let cipher = tokio::task::spawn_blocking(move || keyfile::load(&dir, initialize))
            .await
            .map_err(|_| Error::Key)??;
        let vault = Self { pool, cipher };
        if let Some(check) = check {
            vault.unseal(KEY_CHECK, &check).map_err(|_| Error::Key)?;
        } else {
            sqlx::query("INSERT INTO vault_key_check (id, sealed) VALUES (1, ?)")
                .bind(vault.seal(KEY_CHECK, &[])?)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(vault)
    }

    pub async fn put(&self, name: &str, value: &SecretString) -> Result<(), Error> {
        let sealed = self.seal(secret_context(name).as_bytes(), value.expose().as_bytes())?;
        sqlx::query(
            "INSERT INTO vault_secrets (name, sealed) VALUES (?, ?)
            ON CONFLICT(name) DO UPDATE SET sealed = excluded.sealed",
        )
        .bind(name)
        .bind(sealed)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, name: &str) -> Result<Option<SecretString>, Error> {
        let sealed: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM vault_secrets WHERE name = ?")
                .bind(name)
                .fetch_optional(&self.pool)
                .await?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let bytes = self.unseal(secret_context(name).as_bytes(), &sealed)?;
        Ok(Some(SecretString::new(
            String::from_utf8(bytes).map_err(|_| Error::Cipher)?,
        )))
    }

    pub async fn remove(&self, name: &str) -> Result<(), Error> {
        sqlx::query("DELETE FROM vault_secrets WHERE name = ?")
            .bind(name)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    fn seal(&self, aad: &[u8], msg: &[u8]) -> Result<Vec<u8>, Error> {
        let mut nonce = XNonce::default();
        getrandom::fill(&mut nonce).map_err(|_| Error::Cipher)?;
        let encrypted = self
            .cipher
            .encrypt(&nonce, Payload { msg, aad })
            .map_err(|_| Error::Cipher)?;
        Ok([nonce.as_slice(), &encrypted].concat())
    }

    fn unseal(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>, Error> {
        let (nonce, msg) = sealed.split_first_chunk::<24>().ok_or(Error::Cipher)?;
        self.cipher
            .decrypt(nonce.into(), Payload { msg, aad })
            .map_err(|_| Error::Cipher)
    }
}
