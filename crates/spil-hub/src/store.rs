use std::path::Path;

use spil_protocol::{ActionInvoke, ActionLifecycle, ActionPhase, StateSnapshot};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection};
use tokio::sync::Mutex;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("SQLite: {0}")]
    Database(#[from] sqlx::Error),
    #[error("invalid state snapshot: {0}")]
    Snapshot(#[from] serde_json::Error),
    #[error("expected a terminal event for the same invocation")]
    InvalidTerminal,
    #[error("invocation already recorded")]
    DuplicateInvocation,
    #[error("action timestamp exceeds SQLite integer range")]
    TimestampOutOfRange,
}

#[derive(Debug)]
pub(crate) struct Store {
    hub_id: String,
    connection: Mutex<SqliteConnection>,
}

impl Store {
    pub(crate) async fn open(path: &Path) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .in_memory(path == Path::new(":memory:"))
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await?;
        let mut tx = connection.begin().await?;
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS hub (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                hub_id TEXT NOT NULL,
                snapshot TEXT
            );
            INSERT INTO hub (id, hub_id) VALUES (1, lower(hex(randomblob(16))))
                ON CONFLICT (id) DO NOTHING;
            CREATE TABLE IF NOT EXISTS action_history (
                invocation TEXT PRIMARY KEY NOT NULL,
                action TEXT NOT NULL,
                phase TEXT NOT NULL CHECK (phase IN ('done', 'failed')),
                at_ms INTEGER
            );",
        )
        .execute(&mut *tx)
        .await?;
        let hub_id = sqlx::query_scalar("SELECT hub_id FROM hub WHERE id = 1")
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Self {
            hub_id,
            connection: Mutex::new(connection),
        })
    }

    pub(crate) fn hub_id(&self) -> &str {
        &self.hub_id
    }

    pub(crate) async fn load(&self) -> Result<Option<StateSnapshot>, StoreError> {
        let snapshot: Option<String> = sqlx::query_scalar("SELECT snapshot FROM hub WHERE id = 1")
            .fetch_one(&mut *self.connection.lock().await)
            .await?;
        Ok(snapshot.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub(crate) async fn save(
        &self,
        action: &ActionInvoke,
        terminal: &ActionLifecycle,
        snapshot: &StateSnapshot,
    ) -> Result<(), StoreError> {
        self.record(action, terminal, Some(snapshot)).await
    }

    /// Real machine state is always ephemeral. Only the demo restores a snapshot.
    pub(crate) async fn record(
        &self,
        action: &ActionInvoke,
        terminal: &ActionLifecycle,
        snapshot: Option<&StateSnapshot>,
    ) -> Result<(), StoreError> {
        if action.invocation != terminal.invocation {
            return Err(StoreError::InvalidTerminal);
        }
        let phase = match terminal.phase {
            ActionPhase::Done => "done",
            ActionPhase::Failed { .. } => "failed",
            ActionPhase::Accepted | ActionPhase::Running => {
                return Err(StoreError::InvalidTerminal);
            }
        };
        let at_ms = terminal
            .at_ms
            .map(i64::try_from)
            .transpose()
            .map_err(|_| StoreError::TimestampOutOfRange)?;
        let snapshot = snapshot.map(serde_json::to_string).transpose()?;
        let mut connection = self.connection.lock().await;
        let mut tx = connection.begin().await?;

        // Parameters and free-form failure messages can contain credentials.
        let inserted = sqlx::query(
            "INSERT INTO action_history (invocation, action, phase, at_ms)
             VALUES (?, ?, ?, ?) ON CONFLICT (invocation) DO NOTHING",
        )
        .bind(action.invocation.as_str())
        .bind(&action.action)
        .bind(phase)
        .bind(at_ms)
        .execute(&mut *tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(StoreError::DuplicateInvocation);
        }
        if let Some(snapshot) = snapshot {
            sqlx::query("UPDATE hub SET snapshot = ? WHERE id = 1 RETURNING id")
                .bind(snapshot)
                .fetch_one(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use spil_protocol::StateValue;

    fn action(id: &str) -> ActionInvoke {
        ActionInvoke {
            invocation: id.into(),
            action: "toggle".into(),
            params: json!({"token": "private-action-parameter"}),
        }
    }

    fn event(id: &str, phase: ActionPhase) -> ActionLifecycle {
        ActionLifecycle {
            invocation: id.into(),
            phase,
            at_ms: Some(1_700_000_000_000),
        }
    }

    fn snapshot(seq: u64) -> StateSnapshot {
        StateSnapshot {
            stream: "mock".into(),
            seq,
            entries: [
                ("active".into(), StateValue::Known(json!(true))),
                ("volume".into(), StateValue::Unknown),
            ]
            .into(),
        }
    }

    #[tokio::test]
    async fn hub_id_is_per_database_and_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let store = Store::open(&path).await.unwrap();
        assert!(path.is_file());
        let id = store.hub_id().to_owned();
        assert!(!id.is_empty());
        drop(store);

        assert_eq!(Store::open(&path).await.unwrap().hub_id(), id);
        let other = Store::open(&dir.path().join("other.sqlite")).await.unwrap();
        assert_ne!(other.hub_id(), id);
    }

    #[tokio::test]
    async fn memory_stores_have_independent_state_and_identity() {
        let store = Store::open(Path::new(":memory:")).await.unwrap();
        assert_eq!(store.load().await.unwrap(), None);
        store
            .save(&action("a"), &event("a", ActionPhase::Done), &snapshot(1))
            .await
            .unwrap();
        assert_eq!(store.load().await.unwrap(), Some(snapshot(1)));
        let other = Store::open(Path::new(":memory:")).await.unwrap();
        assert_ne!(store.hub_id(), other.hub_id());
        assert_eq!(other.load().await.unwrap(), None);
    }

    #[tokio::test]
    async fn only_matching_terminal_events_can_be_saved() {
        let store = Store::open(Path::new(":memory:")).await.unwrap();
        for invalid in [
            event("a", ActionPhase::Accepted),
            event("a", ActionPhase::Running),
            event("b", ActionPhase::Done),
        ] {
            assert!(matches!(
                store.save(&action("a"), &invalid, &snapshot(1)).await,
                Err(StoreError::InvalidTerminal)
            ));
            assert_eq!(store.load().await.unwrap(), None);
        }
        store
            .save(&action("a"), &event("a", ActionPhase::Done), &snapshot(1))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn duplicate_after_reopen_cannot_overwrite_the_latest_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hub.sqlite");
        let store = Store::open(&path).await.unwrap();
        let done = event("a", ActionPhase::Done);
        store.save(&action("a"), &done, &snapshot(1)).await.unwrap();
        let mut failed = event(
            "b",
            ActionPhase::Failed {
                reason: "private-error-detail".into(),
            },
        );
        failed.at_ms = None;
        store
            .save(&action("b"), &failed, &snapshot(2))
            .await
            .unwrap();
        drop(store);

        let store = Store::open(&path).await.unwrap();
        assert_eq!(store.load().await.unwrap(), Some(snapshot(2)));
        assert!(matches!(
            store.save(&action("a"), &done, &snapshot(3)).await,
            Err(StoreError::DuplicateInvocation)
        ));
        assert_eq!(store.load().await.unwrap(), Some(snapshot(2)));
        let history: Vec<(String, String, String, Option<i64>)> = sqlx::query_as(
            "SELECT invocation, action, phase, at_ms FROM action_history ORDER BY invocation",
        )
        .fetch_all(&mut *store.connection.lock().await)
        .await
        .unwrap();
        assert_eq!(
            history,
            [
                (
                    "a".into(),
                    "toggle".into(),
                    "done".into(),
                    Some(1_700_000_000_000)
                ),
                ("b".into(), "toggle".into(), "failed".into(), None),
            ]
        );
        drop(store);
        let bytes = std::fs::read(path).unwrap();
        assert!(!bytes.windows(8).any(|s| s == b"private-"));
    }

    async fn history_count(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM action_history")
            .fetch_one(&mut *store.connection.lock().await)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn failed_snapshot_write_rolls_back_history() {
        let store = Store::open(Path::new(":memory:")).await.unwrap();
        let done = event("a", ActionPhase::Done);
        sqlx::query(
            "CREATE TRIGGER reject_snapshot BEFORE UPDATE ON hub
             BEGIN SELECT RAISE(ABORT, 'snapshot rejected'); END",
        )
        .execute(&mut *store.connection.lock().await)
        .await
        .unwrap();
        assert!(store.save(&action("a"), &done, &snapshot(1)).await.is_err());
        assert_eq!(store.load().await.unwrap(), None);
        assert_eq!(history_count(&store).await, 0);
        sqlx::query("DROP TRIGGER reject_snapshot")
            .execute(&mut *store.connection.lock().await)
            .await
            .unwrap();
        store.save(&action("a"), &done, &snapshot(1)).await.unwrap();
        assert_eq!(store.load().await.unwrap(), Some(snapshot(1)));
    }

    #[tokio::test]
    async fn missing_hub_row_prevents_committing_history_alone() {
        let store = Store::open(Path::new(":memory:")).await.unwrap();
        sqlx::query("DELETE FROM hub")
            .execute(&mut *store.connection.lock().await)
            .await
            .unwrap();
        let done = event("a", ActionPhase::Done);
        assert!(store.save(&action("a"), &done, &snapshot(1)).await.is_err());
        assert_eq!(history_count(&store).await, 0);
    }

    #[tokio::test]
    async fn corrupt_snapshot_is_not_treated_as_an_empty_database() {
        let store = Store::open(Path::new(":memory:")).await.unwrap();
        sqlx::query("UPDATE hub SET snapshot = '{}'")
            .execute(&mut *store.connection.lock().await)
            .await
            .unwrap();
        assert!(matches!(store.load().await, Err(StoreError::Snapshot(_))));
    }
}
