use std::path::Path;

use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{Error, Mode, Report};

pub(crate) fn now() -> Result<String, time::error::Format> {
    OffsetDateTime::now_utc().format(&Rfc3339)
}

/// Append-only resolution journal. Store this on the hub, outside the config checkout.
#[derive(Debug)]
pub struct Audit(SqliteConnection);

#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub at: String,
    pub actor: String,
    pub mode: Mode,
    pub report: Report,
}

impl Audit {
    pub async fn open(path: &Path) -> Result<Self, Error> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let mut connection = SqliteConnection::connect_with(&options).await?;
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS asset_audit (
            id INTEGER PRIMARY KEY, record TEXT NOT NULL
        )",
        )
        .execute(&mut connection)
        .await?;
        Ok(Self(connection))
    }

    pub async fn recent(&mut self, limit: u32) -> Result<Vec<Record>, Error> {
        let records: Vec<String> =
            sqlx::query_scalar("SELECT record FROM asset_audit ORDER BY id DESC LIMIT ?")
                .bind(i64::from(limit))
                .fetch_all(&mut self.0)
                .await?;
        records
            .iter()
            .map(|record| Ok(serde_json::from_str(record)?))
            .collect()
    }

    pub(crate) async fn append(
        &mut self,
        actor: &str,
        mode: Mode,
        report: &Report,
    ) -> Result<(), Error> {
        let record = Record {
            at: now()?,
            actor: actor.to_owned(),
            mode,
            report: report.clone(),
        };
        sqlx::query("INSERT INTO asset_audit (record) VALUES (?)")
            .bind(serde_json::to_string(&record)?)
            .execute(&mut self.0)
            .await?;
        Ok(())
    }
}
