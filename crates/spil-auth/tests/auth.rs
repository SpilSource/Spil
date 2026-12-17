#![allow(clippy::unwrap_used)]

use spil_auth::{Auth, Error};
use spil_protocol::SecretString;
use sqlx::SqlitePool;
use tempfile::tempdir;

const PASSWORD: &str = "abcdefghijké";

async fn pool() -> SqlitePool {
    SqlitePool::connect("sqlite::memory:").await.unwrap()
}

#[tokio::test]
async fn first_run_requires_twelve_characters_not_bytes() {
    let pool = pool().await;
    let dir = tempdir().unwrap();
    for password in [None, Some(""), Some("abcdefghijé")] {
        let err = Auth::open(pool.clone(), dir.path(), password.map(SecretString::new))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SPIL_ADMIN_PASSWORD"));
        assert!(!format!("{err:?}").contains("abcdefghij"));
    }
}

#[tokio::test]
async fn password_and_sessions_survive_restart_and_bootstrap_cannot_reset_them() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("hub.db");
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&db)
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(options.clone()).await.unwrap();
    let auth = Auth::open(pool.clone(), dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    assert!(auth.verify_password(PASSWORD).await.unwrap());
    let original = auth.issue("ipad").await.unwrap();
    let current = auth.refresh(&original.refresh).await.unwrap();
    assert!(!format!("{auth:?}").contains(PASSWORD));
    for value in [&current.refresh, &current.access] {
        assert!(!format!("{current:?}").contains(value));
    }
    pool.close().await;
    let bytes = std::fs::read(db).unwrap();
    for secret in [
        PASSWORD,
        "$argon2",
        &original.refresh,
        &current.access,
        &current.refresh,
    ] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    let pool = SqlitePool::connect_with(options).await.unwrap();
    let auth = Auth::open(pool.clone(), dir.path(), None).await.unwrap();
    assert_eq!(auth.access(&current.access).await.unwrap(), "ipad");
    let replacement = "replacement password";
    let auth = Auth::open(pool, dir.path(), Some(SecretString::new(replacement)))
        .await
        .unwrap();
    assert!(!auth.verify_password(replacement).await.unwrap());
    assert!(auth.verify_password(PASSWORD).await.unwrap());
    assert!(auth.refresh(&original.refresh).await.is_err());
    assert!(auth.access(&current.access).await.is_err());
    assert!(auth.refresh(&current.refresh).await.is_err());
}

#[tokio::test]
async fn failures_are_throttled_across_handles_and_restarts() {
    let dir = tempdir().unwrap();
    let pool = pool().await;
    let auth = Auth::open(pool.clone(), dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    assert!(auth.verify_password(PASSWORD).await.unwrap());
    let mut attempts = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let auth = auth.clone();
        attempts.spawn(async move { auth.verify_password("incorrect").await });
    }
    let mut rejected = 0;
    while let Some(result) = attempts.join_next().await {
        match result.unwrap() {
            Ok(false) => rejected += 1,
            other => assert!(matches!(other, Err(Error::RateLimited)), "{other:?}"),
        }
    }
    assert_eq!(rejected, 5);
    let reopened = Auth::open(pool.clone(), dir.path(), None).await.unwrap();
    assert!(matches!(
        reopened.verify_password(PASSWORD).await,
        Err(Error::RateLimited)
    ));
    sqlx::query("UPDATE auth_attempts SET at = at - 61")
        .execute(&pool)
        .await
        .unwrap();
    assert!(reopened.verify_password(PASSWORD).await.unwrap());
}

#[tokio::test]
async fn a_missing_or_wrong_private_key_never_resets_the_admin() {
    let dir = tempdir().unwrap();
    let pool = pool().await;
    let open = || Auth::open(pool.clone(), dir.path(), Some(SecretString::new(PASSWORD)));
    open().await.unwrap();
    let key = dir.path().join("auth.key");
    assert!(key.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(key.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    std::fs::write(&key, [0; 32]).unwrap();
    assert!(open().await.is_err());
    std::fs::remove_file(&key).unwrap();
    assert!(open().await.is_err());
    assert!(!key.exists());
}

#[tokio::test]
async fn tokens_are_distinct_and_device_revocation_covers_all_sessions() {
    let dir = tempdir().unwrap();
    let auth = Auth::open(pool().await, dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    let a = auth.issue("device").await.unwrap();
    let b = auth.issue("device").await.unwrap();
    let c = auth.issue("other").await.unwrap();
    assert_ne!(a.access, a.refresh);
    assert_ne!(a.refresh, b.refresh);
    assert_ne!(a.access, b.access);
    assert!(auth.access(&a.refresh).await.is_err());
    assert!(auth.refresh(&a.access).await.is_err());
    assert!(auth.refresh("garbage").await.is_err());
    assert!(auth.access("").await.is_err());
    let next = auth.refresh(&a.refresh).await.unwrap();
    assert_ne!(a.refresh, next.refresh);
    assert_ne!(a.access, next.access);
    assert!(auth.access(&a.access).await.is_err());
    assert_eq!(auth.access(&next.access).await.unwrap(), "device");
    auth.revoke("device").await.unwrap();
    auth.revoke("device").await.unwrap();
    for tokens in [next, b] {
        assert!(auth.access(&tokens.access).await.is_err());
        assert!(auth.refresh(&tokens.refresh).await.is_err());
    }
    assert_eq!(auth.access(&c.access).await.unwrap(), "other");
    assert!(auth.refresh(&c.refresh).await.is_ok());
}

#[tokio::test]
async fn five_minute_access_and_absolute_thirty_day_refresh_expiry() {
    let dir = tempdir().unwrap();
    let pool = pool().await;
    let auth = Auth::open(pool.clone(), dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    let tokens = auth.issue("desk").await.unwrap();
    assert_eq!(auth.access(&tokens.access).await.unwrap(), "desk");
    let lifetime: i64 = sqlx::query_scalar("SELECT expires_at - created_at FROM auth_sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(lifetime, 30 * 86400 * 1_000_000);
    sqlx::query("UPDATE auth_tokens SET issued_at = issued_at - 295000000")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(auth.access(&tokens.access).await.unwrap(), "desk");
    sqlx::query("UPDATE auth_tokens SET issued_at = issued_at - 5000000")
        .execute(&pool)
        .await
        .unwrap();
    assert!(auth.access(&tokens.access).await.is_err());
    let rotated = auth.refresh(&tokens.refresh).await.unwrap();
    assert_eq!(auth.access(&rotated.access).await.unwrap(), "desk");
    sqlx::query("UPDATE auth_sessions SET expires_at = 0")
        .execute(&pool)
        .await
        .unwrap();
    assert!(auth.access(&rotated.access).await.is_err());
    assert!(auth.refresh(&rotated.refresh).await.is_err());
}

#[tokio::test]
async fn replay_of_an_older_generation_revokes_only_its_family() {
    let dir = tempdir().unwrap();
    let auth = Auth::open(pool().await, dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    let first = auth.issue("desk").await.unwrap();
    let sibling = auth.issue("desk").await.unwrap();
    let second = auth.refresh(&first.refresh).await.unwrap();
    let third = auth.refresh(&second.refresh).await.unwrap();
    assert_eq!(auth.access(&third.access).await.unwrap(), "desk");
    assert!(matches!(
        auth.refresh(&first.refresh).await,
        Err(Error::InvalidToken)
    ));
    assert!(matches!(
        auth.access(&third.access).await,
        Err(Error::InvalidToken)
    ));
    assert!(matches!(
        auth.refresh(&third.refresh).await,
        Err(Error::InvalidToken)
    ));
    assert_eq!(auth.access(&sibling.access).await.unwrap(), "desk");
    assert!(auth.refresh(&sibling.refresh).await.is_ok());
}

#[tokio::test]
async fn racing_refreshes_cannot_fork_or_resurrect_a_session() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("hub.db");
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(db)
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(options.clone()).await.unwrap();
    let a = Auth::open(pool, dir.path(), Some(SecretString::new(PASSWORD)))
        .await
        .unwrap();
    let b = Auth::open(
        SqlitePool::connect_with(options).await.unwrap(),
        dir.path(),
        None,
    )
    .await
    .unwrap();
    let tokens = a.issue("deck").await.unwrap();
    assert_eq!(b.access(&tokens.access).await.unwrap(), "deck");
    let (left, right) = tokio::join!(a.refresh(&tokens.refresh), b.refresh(&tokens.refresh));
    assert!(left.is_err() || right.is_err());
    for result in [left, right] {
        match result {
            Ok(pair) => {
                assert!(a.access(&pair.access).await.is_err());
                assert!(b.refresh(&pair.refresh).await.is_err());
            }
            Err(error) => assert!(matches!(error, Error::InvalidToken), "{error}"),
        }
    }
    assert!(b.access(&tokens.access).await.is_err());
}
