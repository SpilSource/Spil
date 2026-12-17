#![allow(clippy::unwrap_used)]

use std::fs;

use spil_protocol::SecretString;
use spil_vault::Vault;
use sqlx::SqlitePool;
use tempfile::{Builder, TempDir};

fn private_dir() -> TempDir {
    let mut builder = Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix("vault").tempdir().unwrap()
}

#[tokio::test]
async fn encrypted_upsert_survives_reopen_and_removal() {
    let dir = private_dir();
    let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let vault = Vault::open(pool.clone(), dir.path()).await.unwrap();
    let secret = SecretString::new("🔒super-sensitive-token");
    assert_eq!(vault.get("token").await.unwrap(), None);
    vault.put("token", &secret).await.unwrap();
    assert_eq!(vault.get("token").await.unwrap().as_ref(), Some(&secret));
    let stored =
        || sqlx::query_scalar::<_, Vec<u8>>("SELECT sealed FROM vault_secrets").fetch_one(&pool);
    let first = stored().await.unwrap();
    assert!(
        !first
            .windows(secret.expose().len())
            .any(|w| w == secret.expose().as_bytes())
    );
    assert!(!format!("{vault:?}").contains(secret.expose()));
    vault.put("token", &secret).await.unwrap();
    assert_ne!(stored().await.unwrap(), first);
    let replacement = SecretString::new("replacement");
    vault.put("token", &replacement).await.unwrap();
    drop(vault);
    let reopened = Vault::open(pool, dir.path()).await.unwrap();
    assert_eq!(reopened.get("token").await.unwrap(), Some(replacement));
    reopened.remove("token").await.unwrap();
    assert_eq!(reopened.get("token").await.unwrap(), None);
}

#[tokio::test]
async fn substitution_and_corruption_fail_closed() {
    let dir = private_dir();
    let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let vault = Vault::open(pool.clone(), dir.path()).await.unwrap();
    vault
        .put("one", &SecretString::new("do-not-log"))
        .await
        .unwrap();
    assert!(vault.get("one").await.unwrap().is_some());
    sqlx::query("UPDATE vault_secrets SET name = 'two'")
        .execute(&pool)
        .await
        .unwrap();
    let err = vault.get("two").await.unwrap_err();
    assert!(!format!("{err:?} {err}").contains("do-not-log"));
    sqlx::query(
        "UPDATE vault_secrets SET name = 'one', sealed = substr(sealed, 1, length(sealed)-1)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(vault.get("one").await.is_err());
    sqlx::query("UPDATE vault_secrets SET sealed = x'00'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(vault.get("one").await.is_err());
}

#[tokio::test]
async fn lost_or_wrong_key_is_never_silently_replaced() {
    let dir = private_dir();
    let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let vault = Vault::open(pool.clone(), dir.path()).await.unwrap();
    vault
        .put("token", &SecretString::new("data"))
        .await
        .unwrap();
    let key = dir.path().join("vault.key");
    assert!(key.is_file());
    let original = fs::read(&key).unwrap();
    fs::remove_file(&key).unwrap();
    assert!(Vault::open(pool.clone(), dir.path()).await.is_err());
    assert!(!key.exists());
    Vault::open(
        SqlitePool::connect("sqlite::memory:").await.unwrap(),
        dir.path(),
    )
    .await
    .unwrap();
    assert_ne!(original, fs::read(&key).unwrap());
    assert!(Vault::open(pool.clone(), dir.path()).await.is_err());
    fs::write(&key, [0; 31]).unwrap();
    assert!(Vault::open(pool, dir.path()).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn keyfile_is_private_and_never_follows_a_symlink() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = private_dir();
    let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
    Vault::open(pool.clone(), dir.path()).await.unwrap();
    let key = dir.path().join("vault.key");
    assert!(key.is_file());
    assert_eq!(
        fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Vault::open(pool.clone(), dir.path()).await.is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    let target = dir.path().join("target");
    fs::rename(&key, &target).unwrap();
    symlink(target, key).unwrap();
    assert!(Vault::open(pool, dir.path()).await.is_err());
}
