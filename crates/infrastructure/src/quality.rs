//! Repair reservations use the same frozen policy and live caps as workers.
//! A review can append its outgoing intent inside the reservation transaction.
use crate::{
    SqliteJournal,
    history::{decode, encode, run_limits, storage},
};
use axiom_engine::{
    clarification::ProjectId,
    history::Error,
    ids::{OperationId, RequestId, RunId},
    parallel::Vector,
    planning::TaskId,
    quality::{BudgetDecision, Exhaustion, ProblemId, RepairBudget, RepairOutcome, Resolution},
    settings::Limit,
};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

pub(super) async fn budget(db: &mut SqliteConnection, run: RunId) -> Result<RepairBudget, Error> {
    let state: Option<String> = sqlx::query_scalar(
        "SELECT (SELECT state FROM repair_events WHERE run_id=runs.run_id
                 ORDER BY sequence DESC LIMIT 1)
         FROM runs WHERE run_id=? AND settings IS NOT NULL",
    )
    .bind(run.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?
    .ok_or(Error::Missing)?;
    Ok(state
        .as_deref()
        .map(decode)
        .transpose()?
        .unwrap_or_default())
}

pub(super) async fn prior_stop(
    db: &mut SqliteConnection,
    run: RunId,
    task: Option<&TaskId>,
    problems: &BTreeSet<ProblemId>,
) -> Result<Option<Exhaustion>, Error> {
    // Answers record how the operator will handle a stop. Neither an answer
    // nor relaxing a ceiling can turn a denied repair into a new grant.
    let row: Option<String> = sqlx::query_scalar(
        "SELECT state FROM active_budget_decisions d WHERE run_id=?1
         AND json_extract(state,'$.task') IS ?2
         AND (?2 IS NOT NULL OR json_extract(state,'$.limit')='RepairCycles' OR EXISTS (
             SELECT 1 FROM json_each(d.state,'$.problems') p
             JOIN json_each(?3) requested ON requested.value=p.value
         )) ORDER BY sequence LIMIT 1",
    )
    .bind(run.to_string())
    .bind(task.map(ToString::to_string))
    .bind(encode(problems)?)
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    row.as_deref().map(decode).transpose()
}

async fn record_stop(
    db: &mut SqliteConnection,
    command: String,
    stop: &Exhaustion,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO budget_decisions(id,run_id,command_id,state,after_event)
                 VALUES(?1,?2,?3,?4,(SELECT coalesce(max(sequence),0) FROM repair_events WHERE run_id=?2))")
        .bind(stop.id.to_string())
        .bind(stop.run.to_string())
        .bind(command)
        .bind(encode(stop)?)
        .execute(db)
        .await
        .map_err(storage)?;
    Ok(())
}

/// Record an existing stop without re-evaluating the current ceiling or
/// granting work. The caller checks prior_stop in the same write transaction.
pub(super) async fn promote_stop(
    db: &mut SqliteConnection,
    run: RunId,
    problems: BTreeSet<ProblemId>,
    maximum: u16,
    used: u16,
) -> Result<(), Error> {
    let id = OperationId::new();
    record_stop(
        db,
        id.to_string(),
        &Exhaustion {
            id,
            run,
            limit: Limit::Attempts,
            maximum,
            used,
            problems,
            task: None,
        },
    )
    .await
}

// These writes are only available inside the reviewer's transaction. The
// scheduler cannot manufacture verification or individually reset attempts.
pub(super) async fn reserve_repair(
    tx: &mut Transaction<'_, Sqlite>,
    run: RunId,
    operation: OperationId,
    problems: BTreeSet<ProblemId>,
) -> Result<(RepairOutcome, RepairBudget), Error> {
    let db = &mut **tx;
    if problems.is_empty() {
        return Err(Error::Stale);
    }
    let previous: Option<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT run_id,problems,kind,state,receipt FROM repair_events WHERE operation=?",
    )
    .bind(operation.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(storage)?;
    let encoded = encode(&problems)?;
    if let Some((owner, keys, kind, state, stop)) = previous {
        if owner != run.to_string() || keys != encoded || kind == "resolved" {
            return Err(Error::Stale);
        }
        let saved: RepairBudget = decode(&state)?;
        let outcome = match stop {
            Some(row) => RepairOutcome::Decision(decode(&row)?),
            None => RepairOutcome::AlreadyGranted {
                cycle: saved.cycles,
            },
        };
        return Ok((outcome, saved));
    }

    let mut current = budget(db, run).await?;
    let result = if let Some(stop) = prior_stop(db, run, None, &problems).await? {
        RepairOutcome::Decision(stop)
    } else {
        let limits = run_limits(db, run).await?;
        let result = current.reserve(run, &problems, limits.cycles, limits.attempts);
        if let RepairOutcome::Decision(stop) = &result {
            record_stop(db, operation.to_string(), stop).await?;
        }
        result
    };
    let (kind, id, receipt) = match &result {
        RepairOutcome::Decision(stop) => ("denied", Some(stop.id.to_string()), Some(encode(stop)?)),
        RepairOutcome::Granted { .. } => ("grant", None, None),
        RepairOutcome::AlreadyGranted { .. } => return Err(Error::Stale),
    };
    sqlx::query(
        "INSERT INTO repair_events(run_id,operation,problems,kind,decision,receipt,state)
         VALUES(?,?,?,?,?,?,?)",
    )
    .bind(run.to_string())
    .bind(operation.to_string())
    .bind(encoded)
    .bind(kind)
    .bind(id)
    .bind(receipt)
    .bind(encode(&current)?)
    .execute(db)
    .await
    .map_err(storage)?;
    Ok((result, current))
}

/// The review boundary has verified these exact keys on this vector. Never
/// infer resolution from an absent finding, a task change or an Inbox answer.
pub(super) async fn record_verification(
    tx: &mut Transaction<'_, Sqlite>,
    run: RunId,
    review: OperationId,
    sequence: i64,
    vector: &Vector,
    problems: &BTreeSet<ProblemId>,
) -> Result<(), Error> {
    if vector.is_empty() || problems.is_empty() {
        return Err(Error::Stale);
    }
    let result = sqlx::query(
        "INSERT INTO repair_verifications(review,run_id,schedule_sequence,vector,problems,after_event)
         SELECT ?1,run_id,sequence,?4,?5,
                (SELECT coalesce(max(sequence),0) FROM repair_events WHERE run_id=?2)
         FROM current_schedules WHERE run_id=?2 AND sequence=?3 AND json_extract(status,'$')='Finished'
         ON CONFLICT(review) DO NOTHING"
    ).bind(review.to_string()).bind(run.to_string()).bind(sequence)
    .bind(encode(vector)?).bind(encode(problems)?).execute(&mut **tx).await.map_err(storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(super) async fn resolve(
    tx: &mut Transaction<'_, Sqlite>,
    run: RunId,
    review: OperationId,
    expected: &RepairBudget,
    problems: &BTreeSet<ProblemId>,
) -> Result<(), Error> {
    let mut current = budget(tx, run).await?;
    if current != *expected || problems.is_empty() {
        return Err(Error::Stale);
    }
    current.attempts.retain(|key, _| !problems.contains(key));
    let result = sqlx::query(
        "INSERT INTO repair_events(run_id,operation,problems,kind,state)
         SELECT v.run_id,v.review,v.problems,'resolved',?1
         FROM repair_verifications v JOIN current_schedules s USING(run_id)
         WHERE v.run_id=?2 AND v.review=?3 AND v.problems=?4 AND v.schedule_sequence=s.sequence
           AND v.after_event=(SELECT coalesce(max(sequence),0) FROM repair_events WHERE run_id=?2)
         ON CONFLICT(operation) DO NOTHING",
    )
    .bind(encode(&current)?)
    .bind(run.to_string())
    .bind(review.to_string())
    .bind(encode(problems)?)
    .execute(&mut **tx)
    .await
    .map_err(storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

impl SqliteJournal {
    /// Read-only guidance for the pipeline. The scheduler rechecks every retry
    /// inside its write transaction, including limits changed after this read.
    pub async fn exhausted_retries(
        &self,
        schedule: &axiom_engine::scheduler::Schedule,
    ) -> Result<BTreeSet<TaskId>, Error> {
        use axiom_engine::scheduler::TaskState;

        let mut stopped = BTreeSet::new();
        let mut failed = schedule
            .tasks
            .iter()
            .filter(|t| t.state == TaskState::Failed)
            .peekable();
        if failed.peek().is_none() {
            return Ok(stopped);
        }
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let attempts = run_limits(&mut tx, schedule.run).await?.attempts;
        for task in failed {
            if task.retry_exhausted(attempts)
                || prior_stop(&mut tx, schedule.run, Some(&task.id), &BTreeSet::new())
                    .await?
                    .is_some()
            {
                stopped.insert(task.id.clone());
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(stopped)
    }

    pub async fn repair_budget(&self, run: RunId) -> Result<RepairBudget, Error> {
        budget(&mut *self.pool.acquire().await.map_err(storage)?, run).await
    }

    pub async fn budget_inbox(
        &self,
        project: Option<ProjectId>,
    ) -> Result<Vec<BudgetDecision>, Error> {
        let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
            "SELECT requests.project_id,p.name,d.state FROM active_budget_decisions d
             JOIN runs USING(run_id) JOIN requests USING(request_id)
             LEFT JOIN projects p ON p.id=requests.project_id
             WHERE (?1 IS NULL OR requests.project_id=?1)
               AND NOT EXISTS (SELECT 1 FROM budget_answers WHERE decision=d.id)
             ORDER BY d.sequence",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.into_iter()
            .map(|(id, project_name, row)| {
                Ok(BudgetDecision {
                    project: ProjectId::parse(&id).map_err(storage)?,
                    project_name,
                    stop: decode(&row)?,
                })
            })
            .collect()
    }

    pub async fn answer_budget(
        &self,
        command: RequestId,
        expected: &Exhaustion,
        answer: Resolution,
    ) -> Result<(), Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let result = sqlx::query(
            "INSERT INTO budget_answers(command_id,decision,answer)
             SELECT ?,id,? FROM active_budget_decisions WHERE id=? AND run_id=? AND state=?
             ON CONFLICT DO NOTHING",
        )
        .bind(command.to_string())
        .bind(encode(&answer)?)
        .bind(expected.id.to_string())
        .bind(expected.run.to_string())
        .bind(encode(expected)?)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        self.record_input(&mut tx, expected.run)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)
    }
}

pub(super) async fn task_stopped(
    db: &mut SqliteConnection,
    run: RunId,
    request: RequestId,
    task: &axiom_engine::scheduler::ScheduledTask,
    maximum: u16,
) -> Result<bool, Error> {
    if prior_stop(db, run, Some(&task.id), &BTreeSet::new())
        .await?
        .is_some()
    {
        return Ok(true);
    }
    if !task.retry_exhausted(maximum) {
        return Ok(false);
    }
    record_stop(
        db,
        request.to_string(),
        &Exhaustion {
            id: OperationId::new(),
            run,
            limit: Limit::Attempts,
            maximum,
            used: task.attempts,
            problems: BTreeSet::new(),
            task: Some(task.id.clone()),
        },
    )
    .await?;
    Ok(true)
}
