use super::*;
use crate::history;

use sqlx::SqliteConnection;

pub(super) async fn list(db: &mut SqliteConnection, run: RunId) -> Result<Vec<Publication>, Error> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM current_publications WHERE run_id=? ORDER BY repository",
    )
    .bind(run.to_string())
    .fetch_all(db)
    .await
    .map_err(storage)?;
    rows.iter()
        .map(|s| history::decode(s).map_err(storage))
        .collect()
}

pub(super) async fn append(
    db: &mut SqliteConnection,
    p: &mut Publication,
    request: RequestId,
) -> Result<(), Error> {
    let next = p.revision.checked_add(1).ok_or(Error::Storage)?;
    p.revision = next;
    let result=sqlx::query("INSERT INTO publication_events(run_id,repository,schedule_sequence,revision,operation,command_id,state)
          SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE ?4=1+(SELECT coalesce(max(revision),0) FROM publication_events
          WHERE run_id=?1 AND repository=?2)")
        .bind(p.destination.run.to_string()).bind(p.destination.repository.to_string()).bind(p.sequence)
        .bind(next).bind(p.operation.to_string()).bind(request.to_string()).bind(history::encode(p).map_err(storage)?)
        .execute(db).await.map_err(storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

impl SqliteJournal {
    pub(super) async fn save_publication(
        &self,
        p: &mut Publication,
        request: RequestId,
    ) -> Result<(), Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        append(&mut tx, p, request).await?;
        self.record_input(&mut tx, p.destination.run)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)
    }
}
