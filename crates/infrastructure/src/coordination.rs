//! Profile coordination shares the admission transaction with run controls.
use crate::SqliteJournal;
use axiom_engine::{ids::RequestId, scheduler::Error};
use sqlx::SqliteConnection;

pub(crate) async fn paused(db: &mut SqliteConnection) -> Result<bool, Error> {
    sqlx::query_scalar("SELECT paused FROM engine_control WHERE id=1")
        .fetch_one(db)
        .await
        .map_err(|_| Error::Storage)
}

impl SqliteJournal {
    pub async fn engine_control(&self) -> Result<(i64, bool), Error> {
        sqlx::query_as("SELECT revision,paused FROM engine_control WHERE id=1")
            .fetch_one(&self.pool)
            .await
            .map_err(|_| Error::Storage)
    }

    pub async fn pause_engine(&self, revision: i64, paused: bool) -> Result<(), Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let written = sqlx::query(
            "UPDATE engine_control SET revision=revision+1,paused=? WHERE id=1 AND revision=?",
        )
        .bind(paused)
        .bind(revision)
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        if written.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        if paused {
            crate::automation::expire(&mut tx, None).await?;
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }

    /// Refuse a repeated envelope even if its first caller disconnected.
    /// The operation-specific journal still owns intent and reconciliation.
    pub async fn claim_request(&self, request: RequestId) -> Result<bool, Error> {
        let result = sqlx::query(
            "INSERT INTO engine_requests(request_id) VALUES (?) ON CONFLICT DO NOTHING",
        )
        .bind(request.to_string())
        .execute(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
        Ok(result.rows_affected() == 1)
    }

    /// An empty profile must neither probe T3 nor create a working directory.
    pub async fn has_worker_work(&self) -> Result<bool, Error> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM active_leases) OR EXISTS(
                SELECT 1 FROM current_schedules s, json_each(s.state,'$.tasks') t
                WHERE json_extract(s.state,'$.state')='Running'
                  AND json_type(t.value,'$.state.Queued') IS NOT NULL)",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(|_| Error::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn upgrade_and_restart_retain_the_pause_and_request_fence() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(
            "DROP TABLE engine_requests; DROP TABLE engine_control; PRAGMA user_version=16;",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        assert_eq!(db.engine_control().await, Ok((0, false)));
        assert_eq!(db.has_worker_work().await, Ok(false));
        let id = RequestId::new();
        assert_eq!(db.claim_request(id).await, Ok(true));
        db.pause_engine(0, true).await.unwrap();
        db.close().await;
        let other = SqliteJournal::open(dir.path()).await.unwrap();
        assert_eq!(other.claim_request(id).await, Ok(false));
        assert_eq!(other.pause_engine(0, false).await, Err(Error::Stale));
        assert_eq!(other.engine_control().await, Ok((1, true)));
    }
}
