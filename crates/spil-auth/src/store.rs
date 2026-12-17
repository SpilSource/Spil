use session_guard::{
    ClaimScope, EventKind, Rotation, SessionEvent, SessionRecord, SessionStore, SessionUpdate,
    StoreError, Supersede, TokenHash, TokenLookup, TokenRecord,
};
use sqlx::{Row, SqliteConnection, SqlitePool, sqlite::SqliteRow};
use time::OffsetDateTime;
use uuid::Uuid;

pub(crate) struct Store(pub(crate) SqlitePool);

pub(crate) fn micros(at: OffsetDateTime) -> i64 {
    (at.unix_timestamp_nanos() / 1000) as i64
}

fn timestamp(value: i64) -> Result<OffsetDateTime, StoreError> {
    Ok(OffsetDateTime::from_unix_timestamp_nanos(
        i128::from(value) * 1000,
    )?)
}

fn session(row: &SqliteRow) -> Result<SessionRecord, StoreError> {
    Ok(SessionRecord {
        id: row.try_get("id")?,
        subject: row.try_get("subject")?,
        created_at: timestamp(row.try_get("created_at")?)?,
        authenticated_at: timestamp(row.try_get("authenticated_at")?)?,
        last_seen_at: timestamp(row.try_get("last_seen_at")?)?,
        expires_at: timestamp(row.try_get("expires_at")?)?,
        step_up_required: row.try_get("step_up_required")?,
        baseline: serde_json::from_str(row.try_get("baseline")?)?,
        origin: serde_json::from_str(row.try_get("origin")?)?,
    })
}

fn token(row: &SqliteRow) -> Result<TokenRecord, StoreError> {
    let bytes: &[u8] = row.try_get("hash")?;
    let optional = |name: &str| -> Result<_, StoreError> {
        row.try_get::<Option<i64>, _>(name)?
            .map(timestamp)
            .transpose()
    };
    Ok(TokenRecord {
        hash: TokenHash::from_bytes(bytes.try_into()?),
        issued_at: timestamp(row.try_get("issued_at")?)?,
        first_used_at: optional("first_used_at")?,
        last_used_at: optional("last_used_at")?,
        superseded_at: optional("superseded_at")?,
    })
}

async fn insert_token(
    db: &mut SqliteConnection,
    id: Uuid,
    hash: &TokenHash,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO auth_tokens(session_id, hash, issued_at) VALUES (?, ?, ?)")
        .bind(id)
        .bind(hash.as_bytes().as_slice())
        .bind(now)
        .execute(db)
        .await?;
    Ok(())
}

async fn rotate(
    db: &mut SqliteConnection,
    id: Uuid,
    now: i64,
    rotation: Rotation,
) -> Result<bool, sqlx::Error> {
    let (hash, before, unpresented) = match rotation.supersede {
        Supersede::Current => (None, None, false),
        Supersede::Exact(hash) => (Some(hash), None, false),
        Supersede::CurrentIssuedBefore(at) => (None, Some(micros(at)), false),
        Supersede::UnpresentedReissue(hash) => (Some(hash), None, true),
    };
    // The conditional write takes SQLite's writer lock before inspecting the current token.
    let changed = sqlx::query(
        "UPDATE auth_tokens SET superseded_at = ?1, access_hash = NULL
         WHERE session_id = ?2 AND superseded_at IS NULL
           AND (?3 IS NULL OR hash = ?3)
           AND (?4 IS NULL OR issued_at < ?4)
           AND (NOT ?5 OR (first_used_at = issued_at AND last_used_at = issued_at))",
    )
    .bind(now)
    .bind(id)
    .bind(hash.as_ref().map(|h| h.as_bytes().as_slice()))
    .bind(before)
    .bind(unpresented)
    .execute(&mut *db)
    .await?;
    if changed.rows_affected() == 0 {
        return Ok(false);
    }
    insert_token(db, id, &rotation.new_token, now).await?;
    sqlx::query("DELETE FROM auth_tokens WHERE session_id = ? AND superseded_at < ?")
        .bind(id)
        .bind(micros(rotation.prune_superseded_before))
        .execute(db)
        .await?;
    Ok(true)
}

impl SessionStore for Store {
    async fn insert_session(&self, s: &SessionRecord, hash: &TokenHash) -> Result<(), StoreError> {
        let mut tx = self.0.begin().await?;
        sqlx::query(
            "INSERT INTO auth_sessions
             (id, subject, created_at, authenticated_at, last_seen_at, expires_at,
              step_up_required, baseline, origin)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(s.id)
        .bind(&s.subject)
        .bind(micros(s.created_at))
        .bind(micros(s.authenticated_at))
        .bind(micros(s.last_seen_at))
        .bind(micros(s.expires_at))
        .bind(s.step_up_required)
        .bind(serde_json::to_string(&s.baseline)?)
        .bind(serde_json::to_string(&s.origin)?)
        .execute(&mut *tx)
        .await?;
        insert_token(&mut tx, s.id, hash, micros(s.created_at)).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn find_by_token(&self, hash: &TokenHash) -> Result<Option<TokenLookup>, StoreError> {
        let row = sqlx::query(
            "SELECT s.*, t.*, EXISTS (
               SELECT 1 FROM auth_tokens n WHERE n.session_id = s.id
                 AND n.seq > t.seq AND n.first_used_at IS NOT NULL
             ) AS newer_used
             FROM auth_tokens t JOIN auth_sessions s ON t.session_id = s.id WHERE t.hash = ?",
        )
        .bind(hash.as_bytes().as_slice())
        .fetch_optional(&self.0)
        .await?;
        row.map(|r| {
            Ok(TokenLookup {
                session: session(&r)?,
                token: token(&r)?,
                newer_token_used: r.try_get("newer_used")?,
            })
        })
        .transpose()
    }

    async fn newer_used_tokens(
        &self,
        hash: &TokenHash,
    ) -> Result<Option<Vec<TokenRecord>>, StoreError> {
        let rows = sqlx::query(
            "SELECT n.* FROM auth_tokens t JOIN auth_tokens n ON n.session_id = t.session_id
             WHERE t.hash = ? AND n.seq > t.seq AND n.first_used_at IS NOT NULL ORDER BY n.seq",
        )
        .bind(hash.as_bytes().as_slice())
        .fetch_all(&self.0)
        .await?;
        rows.iter().map(token).collect::<Result<_, _>>().map(Some)
    }

    async fn reissued_tokens_since(
        &self,
        id: Uuid,
        since: OffsetDateTime,
    ) -> Result<Option<u32>, StoreError> {
        Ok(Some(
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM auth_tokens
             WHERE session_id = ? AND issued_at >= ? AND first_used_at = issued_at",
            )
            .bind(id)
            .bind(micros(since))
            .fetch_one(&self.0)
            .await?,
        ))
    }

    async fn apply(&self, update: &SessionUpdate) -> Result<bool, StoreError> {
        let mut tx = self.0.begin().await?;
        let id = update.session_id;
        let now = micros(update.now);
        let rotated = match update.rotation {
            Some(r) => rotate(&mut tx, id, now, r).await?,
            None => false,
        };
        if let Some(hash) = update.mark_used {
            let reissued = rotated && update.rotation.is_some_and(|r| r.new_token == hash);
            sqlx::query(
                "UPDATE auth_tokens SET first_used_at = COALESCE(first_used_at, ?1),
                 last_used_at = CASE WHEN ?2 THEN ?1 ELSE MAX(?1, issued_at + 1) END
                 WHERE session_id = ?3 AND hash = ?4",
            )
            .bind(now)
            .bind(reissued)
            .bind(id)
            .bind(hash.as_bytes().as_slice())
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "UPDATE auth_sessions SET last_seen_at = ?, baseline = COALESCE(?, baseline),
             step_up_required = COALESCE(?, step_up_required),
             authenticated_at = COALESCE(?, authenticated_at) WHERE id = ?",
        )
        .bind(now)
        .bind(
            update
                .baseline
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
        )
        .bind(update.step_up_required)
        .bind(update.authenticated_at.map(micros))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rotated)
    }

    async fn delete_session(&self, id: Uuid) -> Result<bool, StoreError> {
        Ok(sqlx::query("DELETE FROM auth_sessions WHERE id = ?")
            .bind(id)
            .execute(&self.0)
            .await?
            .rows_affected()
            > 0)
    }

    async fn delete_subject_sessions(&self, subject: &str) -> Result<Vec<Uuid>, StoreError> {
        Ok(
            sqlx::query_scalar("DELETE FROM auth_sessions WHERE subject = ? RETURNING id")
                .bind(subject)
                .fetch_all(&self.0)
                .await?,
        )
    }

    async fn list_subject_sessions(&self, subject: &str) -> Result<Vec<SessionRecord>, StoreError> {
        sqlx::query("SELECT * FROM auth_sessions WHERE subject = ?")
            .bind(subject)
            .fetch_all(&self.0)
            .await?
            .iter()
            .map(session)
            .collect()
    }

    async fn delete_expired(
        &self,
        now: OffsetDateTime,
        idle: OffsetDateTime,
    ) -> Result<u64, StoreError> {
        Ok(
            sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ? OR last_seen_at <= ?")
                .bind(micros(now))
                .bind(micros(idle))
                .execute(&self.0)
                .await?
                .rows_affected(),
        )
    }

    async fn record_event(&self, event: &SessionEvent) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO auth_events(at, session_id, kind, enforced) VALUES (?, ?, ?, ?)")
            .bind(micros(event.at))
            .bind(event.session_id)
            .bind(event.kind.as_str())
            .bind(event.enforced)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    async fn delete_events_before(&self, cutoff: OffsetDateTime) -> Result<u64, StoreError> {
        sqlx::query("DELETE FROM auth_claims WHERE at < ?")
            .bind(micros(cutoff))
            .execute(&self.0)
            .await?;
        Ok(sqlx::query("DELETE FROM auth_events WHERE at < ?")
            .bind(micros(cutoff))
            .execute(&self.0)
            .await?
            .rows_affected())
    }

    async fn claim_event(
        &self,
        scope: ClaimScope<'_>,
        kind: EventKind,
        now: OffsetDateTime,
        window: time::Duration,
    ) -> Result<bool, StoreError> {
        let scope = match scope {
            ClaimScope::Session(id) => format!("session:{id}"),
            ClaimScope::Subject(s) => format!("subject:{s}"),
            _ => return Err("unsupported event scope".into()),
        };
        Ok(sqlx::query(
            "INSERT INTO auth_claims(scope, kind, at) VALUES (?, ?, ?)
             ON CONFLICT(scope, kind) DO UPDATE SET at = excluded.at WHERE at <= ?",
        )
        .bind(scope)
        .bind(kind.as_str())
        .bind(micros(now))
        .bind(micros(now - window))
        .execute(&self.0)
        .await?
        .rows_affected()
            > 0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    session_guard::store_conformance!(|| async {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&pool)
            .await
            .unwrap();
        Store(pool)
    });
}
