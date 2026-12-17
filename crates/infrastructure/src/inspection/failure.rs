//! A failed correction may never reach the next review. Check its charged
//! budget when the scheduler records the failure, under the same write lock.
use super::{Error, ProblemId, Stage, history, journal, quality, storage};
use axiom_engine::{planning::TaskId, scheduler::Schedule};
use sqlx::{Connection, SqliteConnection};
use std::collections::BTreeSet;

/// Return true when the repair journal owns this failure. Its generated
/// task's local attempt counter cannot describe the problem's full streak.
pub(crate) async fn handled(
    db: &mut SqliteConnection,
    schedule: &Schedule,
    task: &TaskId,
) -> Result<bool, Error> {
    if !schedule.derived.contains_key(task) {
        return Ok(false);
    }
    let run = schedule.run;
    let Some(mut review) = journal::latest(db, run).await? else {
        return Ok(false);
    };
    if review.candidate().operations.contains_key(task) {
        return Ok(false);
    }
    if review.stage != Stage::Repairing {
        // Other leases may still settle after a stop has been recorded.
        return Ok(review.stage == Stage::Exhausted);
    }

    // Only problems in this batch were charged. A previous report may
    // also contain stopped or disputed findings with no corrective task.
    let row: String = sqlx::query_scalar(
        "SELECT problems FROM repair_events WHERE run_id=? AND kind='grant'
         ORDER BY sequence DESC LIMIT 1",
    )
    .bind(run.to_string())
    .fetch_one(&mut *db)
    .await
    .map_err(storage)?;
    let mut keys: BTreeSet<ProblemId> = history::decode(&row).map_err(storage)?;
    let limits = history::run_limits(db, run).await.map_err(storage)?;
    let spent = quality::budget(db, run).await.map_err(storage)?;
    if spent.cycles < limits.cycles {
        keys.retain(|key| {
            spent
                .attempts
                .get(key)
                .is_some_and(|&n| n >= limits.attempts)
        });
    }
    if keys.is_empty() {
        return Ok(true);
    }

    // SQLx nests this savepoint in the scheduler transaction. A lost
    // schedule comparison rolls back both the decision and review event.
    let mut tx = db.begin().await.map_err(storage)?;
    review.stopped.extend(keys.iter().cloned());
    keys.retain(|key| {
        review
            .findings
            .iter()
            .any(|f| f.key == *key && f.blocking())
    });
    if !keys.is_empty() {
        journal::deny(&mut tx, run, keys).await?;
    }
    review.stage = Stage::Exhausted;
    journal::append(&mut tx, &mut review).await?;
    tx.commit().await.map_err(storage)?;
    Ok(true)
}
