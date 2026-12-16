//! SQLite journal for one desktop profile. Each transition is a full snapshot.
use axiom_engine::clarification::{Error, Journal, Run};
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
        match version {
            0 => {
                sqlx::raw_sql(include_str!("../migrations/0001_clarifications.sql"))
                    .execute(&mut *tx)
                    .await
                    .map_err(|_| Error::Storage)?;
            }
            1 => (),
            _ => return Err(Error::NewerSchema),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn future_schema_is_rejected_without_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::query("PRAGMA user_version = 2")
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
        assert_eq!(version, 2);
    }
}
