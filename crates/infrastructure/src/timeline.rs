//! Read-only projections of existing records. No second clock or event log.
use crate::{
    SqliteJournal,
    history::{decode, storage},
};
use axiom_engine::{
    clarification::ProjectId,
    history::{Error, Status},
    ids::RunId,
    planning::TaskId,
    scheduler::{Schedule, TaskState},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Disposition {
    Answered(axiom_engine::decisions::Answer),
    Resolved,
    Expired,
    Revised,
    Interrupted,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub operation: Option<axiom_engine::ids::OperationId>,
    pub attempts: u32,
    pub seconds: Option<u64>,
    pub files: Vec<String>,
    pub diff: Option<String>,
    pub events: Vec<(String, String)>,
}

impl SqliteJournal {
    /// Reuse the scheduler's extension projection for repairs and additional
    /// checks. Never write these derived tasks back into a planning revision.
    pub async fn execution_plans(
        &self,
        project: ProjectId,
    ) -> Result<Vec<axiom_engine::planning::Generation>, Error> {
        let mut plans = self.generations(project).await.map_err(storage)?;
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let extended: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT e.run_id FROM schedule_extensions e JOIN current_schedules s
             ON s.run_id=e.run_id AND e.sequence<=s.sequence WHERE s.project_id=?",
        )
        .bind(project.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(storage)?;
        for run in extended {
            let run = RunId::parse(&run).map_err(storage)?;
            if let Some(plan) = plans.iter_mut().find(|g| g.input.run == run)
                && let Some((_, projected)) = crate::scheduler::load(&mut tx, run)
                    .await
                    .map_err(storage)?
                && projected.input.project == project
            {
                *plan = projected;
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(plans)
    }

    /// Elapsed wall time from original intent through the last workflow
    /// receipt. For an active run use SQLite's UTC clock. Never substitute
    /// the desktop launch time when a historical timestamp is absent.
    /// The v7 index disambiguates legacy collisions with a workflow prefix.
    /// Keep it for index joins and use the UUID suffix for the original rows.
    pub async fn durations(&self, project: ProjectId) -> Result<BTreeMap<RunId, u64>, Error> {
        type Row = (String, String, Option<i64>, Option<i64>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT substr(r.run_id,-36),coalesce(s.status,p.status),unixepoch('now')-unixepoch(r.created),
            unixepoch(coalesce(s.recorded_at,
                CASE json_extract(q.intent,'$.workflow')
                    WHEN 'Planning' THEN (SELECT recorded_at FROM planning WHERE run_id=substr(r.run_id,-36) AND sequence=p.revision)
                    WHEN 'Implementation' THEN (SELECT recorded_at FROM features WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
                    WHEN 'Clarification' THEN (SELECT recorded_at FROM clarifications WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
                END))-unixepoch(r.created)
            FROM runs r JOIN requests q USING(request_id) JOIN progress p USING(run_id)
            LEFT JOIN current_schedules s USING(run_id)
            WHERE q.project_id=? AND p.revision=(SELECT max(revision) FROM progress WHERE run_id=r.run_id)"
        )
        .bind(project.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        let mut times = BTreeMap::new();
        for (run, status, now, last) in rows {
            let time = if decode::<Status>(&status)? == Status::Active {
                now
            } else {
                last
            };
            if let Some(seconds) = time.and_then(|t| u64::try_from(t).ok()) {
                times.insert(RunId::parse(&run).map_err(storage)?, seconds);
            }
        }
        Ok(times)
    }

    /// An interrupted grant has its own cancellation receipt. Cancelling a
    /// queued retry only withdraws it and never revives a previous attempt.
    pub async fn displayed_operation(
        &self,
        schedule: &Schedule,
        id: &TaskId,
    ) -> Result<Option<axiom_engine::ids::OperationId>, Error> {
        let Some(task) = schedule.tasks.iter().find(|t| &t.id == id) else {
            return Ok(None);
        };
        let Some(op) = task.current_operation() else {
            return Ok(None);
        };
        if task.state == TaskState::Cancelled {
            let interrupted: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM schedules WHERE run_id=? AND related_operation=?
                 AND sequence<=? AND kind='Cancelled')",
            )
            .bind(schedule.run.to_string())
            .bind(op.to_string())
            .bind(schedule.sequence)
            .fetch_one(&self.pool)
            .await
            .map_err(storage)?;
            if !interrupted {
                return Ok(None);
            }
        }
        Ok(Some(op))
    }

    /// The stable task ID can appear in another run or a prior attempt.
    /// Restrict every event and patch to the selected grant.
    pub async fn task_details(&self, run: RunId, id: &TaskId) -> Result<Details, Error> {
        let row: Option<String> =
            sqlx::query_scalar("SELECT state FROM current_schedules WHERE run_id=?")
                .bind(run.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(storage)?;
        let Some(row) = row else {
            return Ok(Details::default());
        };
        let schedule: Schedule = decode(&row)?;
        if schedule.run != run {
            return Err(Error::Storage);
        }
        let Some(task) = schedule.tasks.iter().find(|t| &t.id == id) else {
            return Ok(Details::default());
        };
        let mut details = Details {
            operation: self.displayed_operation(&schedule, id).await?,
            attempts: task.attempts.into(),
            ..Details::default()
        };
        let Some(op) = details.operation else {
            return Ok(details);
        };
        let events: Vec<(String, String)> = sqlx::query_as(
            "SELECT recorded_at,kind FROM schedules WHERE run_id=? AND related_operation=?
             AND sequence<=? ORDER BY sequence DESC LIMIT 20",
        )
        .bind(run.to_string())
        .bind(op.to_string())
        .bind(schedule.sequence)
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        details.events = events;
        let elapsed: Option<i64> = sqlx::query_scalar(
            "SELECT unixepoch(CASE WHEN ?4 THEN 'now' ELSE (
               SELECT recorded_at FROM schedules WHERE run_id=?1 AND related_operation=?2
               AND sequence<=?3 AND kind IN ('Succeeded','Failed','Cancelled','RecoverPrelaunch')
               ORDER BY sequence LIMIT 1) END)-unixepoch(recorded_at)
             FROM schedules WHERE run_id=?1 AND operation=?2 AND sequence<=?3",
        )
        .bind(run.to_string())
        .bind(op.to_string())
        .bind(schedule.sequence)
        .bind(matches!(task.state, TaskState::Active(_)))
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?
        .flatten();
        details.seconds = elapsed.and_then(|value| value.try_into().ok());
        if let Some(candidate) = self
            .worker_run(op)
            .await
            .map_err(storage)?
            .and_then(|w| w.implementation)
            .and_then(|i| i.candidate)
        {
            details.files = candidate.files;
            details.diff = Some(candidate.diff);
        }
        Ok(details)
    }
}
