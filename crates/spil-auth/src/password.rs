use std::{
    fs,
    io::{self, Write},
    path::Path,
    sync::Arc,
};

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::Aead};
use spil_protocol::SecretString;
use sqlx::SqlitePool;
use tempfile::NamedTempFile;
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::Error;

// Each Argon2id job uses 19 MiB. Keep the permit on the worker even if the request is cancelled.
static WORKERS: Semaphore = Semaphore::const_new(2);

fn cipher(dir: &Path, bootstrap: bool) -> Result<XChaCha20Poly1305, Error> {
    let path = dir.join("auth.key");
    if bootstrap && !path.try_exists()? {
        fs::create_dir_all(dir)?;
        let mut file = NamedTempFile::new_in(dir)?;
        let mut key = [0; 32];
        getrandom::fill(&mut key)?;
        file.write_all(&key)?;
        file.as_file().sync_all()?;
        if let Err(e) = file.persist_noclobber(&path)
            && e.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e.error.into());
        }
    }
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() != 32 {
        return Err(Error::InvalidVerifier);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(Error::KeyPermissions);
        }
    }
    XChaCha20Poly1305::new_from_slice(&fs::read(path)?).map_err(|_| Error::InvalidVerifier)
}

fn decrypt(dir: &Path, sealed: &[u8]) -> Result<PasswordHash, Error> {
    let (nonce, ciphertext) = sealed
        .split_first_chunk::<24>()
        .ok_or(Error::InvalidVerifier)?;
    let bytes = cipher(dir, false)?
        .decrypt(nonce.into(), ciphertext)
        .map_err(|_| Error::InvalidVerifier)?;
    let phc = std::str::from_utf8(&bytes).map_err(|_| Error::InvalidVerifier)?;
    PasswordHash::new(phc).map_err(|_| Error::InvalidVerifier)
}

pub(crate) async fn open(
    pool: &SqlitePool,
    dir: &Path,
    initial: Option<SecretString>,
) -> Result<Arc<PasswordHash>, Error> {
    // Serialize the first-run decision, including key publication, across hub processes.
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let saved: Option<Vec<u8>> = sqlx::query_scalar("SELECT verifier FROM auth_admin WHERE id = 1")
        .fetch_optional(&mut *tx)
        .await?;
    let dir = dir.to_owned();
    if let Some(sealed) = saved {
        tx.commit().await?;
        return spawn_blocking(move || decrypt(&dir, &sealed).map(Arc::new)).await?;
    }

    let password = initial
        .filter(|s| s.expose().chars().count() >= 12)
        .ok_or(Error::InitialPassword)?;
    let permit = WORKERS.acquire().await.map_err(|_| Error::RateLimited)?;
    let (hash, sealed) = spawn_blocking(move || {
        let _permit = permit;
        let hash = Argon2::default()
            .hash_password(password.expose().as_bytes())
            .map_err(|_| Error::InvalidVerifier)?;
        let mut nonce = [0; 24];
        getrandom::fill(&mut nonce)?;
        let mut sealed = nonce.to_vec();
        let ciphertext = cipher(&dir, true)?
            .encrypt((&nonce).into(), hash.to_string().as_bytes())
            .map_err(|_| Error::InvalidVerifier)?;
        sealed.extend_from_slice(&ciphertext);
        Ok::<_, Error>((hash, sealed))
    })
    .await??;
    sqlx::query("INSERT INTO auth_admin(id, verifier) VALUES (1, ?)")
        .bind(sealed)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Arc::new(hash))
}

pub(crate) async fn verify(
    pool: &SqlitePool,
    hash: Arc<PasswordHash>,
    password: &str,
) -> Result<bool, Error> {
    // Reserve before hashing: in-flight and abandoned attempts count against the same budget.
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM auth_attempts WHERE at <= unixepoch() - 60")
        .execute(&mut *tx)
        .await?;
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO auth_attempts(at)
         SELECT unixepoch() WHERE (SELECT COUNT(*) FROM auth_attempts) < 5 RETURNING id",
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let id = id.ok_or(Error::RateLimited)?;
    let permit = WORKERS.acquire().await.map_err(|_| Error::RateLimited)?;
    let password = SecretString::new(password);
    let valid = spawn_blocking(move || {
        let _permit = permit;
        match Argon2::default().verify_password(password.expose().as_bytes(), hash.as_ref()) {
            Ok(()) => Ok(true),
            Err(password_hash::Error::PasswordInvalid) => Ok(false),
            Err(_) => Err(Error::InvalidVerifier),
        }
    })
    .await??;
    if valid {
        sqlx::query("DELETE FROM auth_attempts WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(valid)
}
