//! SQLite journal for one desktop profile. Each transition is a full snapshot.
mod candidate;
mod git;
pub use git::Git;

use axiom_engine::clarification::{Error, Journal, Run};
use axiom_engine::feature;
use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::path::Path;

#[derive(Clone)]
pub struct SqliteJournal(SqlitePool);

impl SqliteJournal {
    pub async fn close(self) {
        self.0.close().await;
    }

    pub async fn open(directory: &Path) -> Result<Self, Error> {
        if !directory.is_absolute() {
            return Err(Error::Storage);
        }
        tokio::fs::create_dir_all(directory)
            .await
            .map_err(|_| Error::Storage)?;
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(directory.join("clarifications.sqlite3"))
                    .create_if_missing(true),
            )
            .await
            .map_err(|_| Error::Storage)?;
        let mut tx = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| Error::Storage)?;
        if version > 3 {
            return Err(Error::NewerSchema);
        }
        if version == 0 {
            sqlx::raw_sql(include_str!("../migrations/0001_clarifications.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 2 {
            sqlx::raw_sql(include_str!("../migrations/0002_features.sql"))
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        if version < 3 {
            // Older engines must not drop implementation data on their next append.
            sqlx::query("PRAGMA user_version = 3")
                .execute(&mut *tx)
                .await
                .map_err(|_| Error::Storage)?;
        }
        tx.commit().await.map_err(|_| Error::Storage)?;
        Ok(Self(pool))
    }
}

impl Journal for SqliteJournal {
    async fn current(&self) -> Result<Option<Run>, Error> {
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT revision, state FROM clarifications ORDER BY revision DESC LIMIT 1",
        )
        .fetch_optional(&self.0)
        .await
        .map_err(|_| Error::Storage)?;
        row.map(|(revision, state)| {
            let run: Run = serde_json::from_str(&state).map_err(|_| Error::Storage)?;
            if run.revision != revision {
                return Err(Error::Storage);
            }
            Ok(run)
        })
        .transpose()
    }

    async fn append(&self, next: &Run) -> Result<(), Error> {
        // One implicit write transaction combines the revision check and append.
        let result = sqlx::query(
            "INSERT INTO clarifications (revision, state)
            SELECT ?1, ?2 WHERE ?1 = 1 + (SELECT coalesce(max(revision), 0) FROM clarifications)",
        )
        .bind(next.revision)
        .bind(serde_json::to_string(next).map_err(|_| Error::Storage)?)
        .execute(&self.0)
        .await
        .map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

impl feature::Journal for SqliteJournal {
    async fn current(&self) -> Result<Option<feature::Run>, feature::Error> {
        let row: Option<(i64, String)> =
            sqlx::query_as("SELECT revision, state FROM features ORDER BY revision DESC LIMIT 1")
                .fetch_optional(&self.0)
                .await
                .map_err(|_| feature::Error::Storage)?;
        tokio::task::spawn_blocking(move || {
            row.map(|(revision, state)| {
                let run: feature::Run =
                    serde_json::from_str(&state).map_err(|_| feature::Error::Storage)?;
                if run.revision != revision {
                    return Err(feature::Error::Storage);
                }
                Ok(run)
            })
            .transpose()
        })
        .await
        .map_err(|_| feature::Error::Storage)?
    }

    async fn append(&self, next: &feature::Run) -> Result<(), feature::Error> {
        let snapshot = next.clone();
        let data = tokio::task::spawn_blocking(move || serde_json::to_string(&snapshot))
            .await
            .map_err(|_| feature::Error::Storage)?
            .map_err(|_| feature::Error::Storage)?;
        let result = sqlx::query(
            "INSERT INTO features (revision, state)
            SELECT ?1, ?2 WHERE ?1 = 1 + (SELECT coalesce(max(revision), 0) FROM features)",
        )
        .bind(next.revision)
        .bind(data)
        .execute(&self.0)
        .await
        .map_err(|_| feature::Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(feature::Error::Stale);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_preserves_clarifications_and_creates_empty_feature_journal() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(
            "DROP TABLE features; PRAGMA user_version = 1;
             INSERT INTO clarifications (revision, state) VALUES (1, 'fixture')",
        )
        .execute(&db.0)
        .await
        .unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let state: String = sqlx::query_scalar("SELECT state FROM clarifications")
            .fetch_one(&db.0)
            .await
            .unwrap();
        assert_eq!(state, "fixture");
        assert!(feature::Journal::current(&db).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn version_two_feature_without_a_brief_remains_readable() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(r#"PRAGMA user_version = 2;
            INSERT INTO features (revision, state) VALUES (1,
              '{"id":"e286e9b4-9a65-448c-ad64-49564c133c76","profile":"local/t3@0.1.16/codex/gpt-6.2-sol/medium",
                "revision":1,"repository":"source","base":"abc","branch":"fixture","path":"checkout",
                "phase":"Preparing","cancelled":false,"project":null,"binding":null}')"#)
            .execute(&db.0).await.unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let run = feature::Journal::current(&db).await.unwrap().unwrap();
        assert_eq!(run.phase, feature::Phase::Preparing);
        assert!(run.implementation.is_none());
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&db.0)
            .await
            .unwrap();
        assert_eq!(version, 3);
    }

    #[tokio::test]
    async fn future_schema_is_rejected_without_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::query("PRAGMA user_version = 4")
            .execute(&db.0)
            .await
            .unwrap();
        assert!(matches!(
            SqliteJournal::open(dir.path()).await,
            Err(Error::NewerSchema)
        ));
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&db.0)
            .await
            .unwrap();
        assert_eq!(version, 4);
    }
}
