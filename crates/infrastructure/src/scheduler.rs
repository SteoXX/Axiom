//! The write lock covers selection, admission and the durable grant only.
//! No checkout inspection, provider call or subprocess runs in a transaction.
use crate::{SqliteJournal, history, planning};
use axiom_engine::{
    ids::RunId,
    planning::{self as plan, Generation, TaskId},
    scheduler::{
        Admission, Control, Error, Launch, Observation, OperationId, Provider, Requirements,
        Schedule, Selection, TaskState,
    },
};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

async fn append(
    db: &mut SqliteConnection,
    s: &Schedule,
    operation: Option<OperationId>,
) -> Result<(), Error> {
    let result = sqlx::query(
        "INSERT INTO schedules(project_id, run_id, plan_sequence, sequence, operation, state, status)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
         WHERE ?4 = 1 + (SELECT coalesce(max(sequence),0) FROM schedules WHERE run_id=?2)",
    )
    .bind(s.project.to_string())
    .bind(s.run.to_string())
    .bind(s.plan_sequence)
    .bind(s.sequence)
    .bind(operation.map(|id| id.to_string()))
    .bind(history::encode(s).map_err(storage)?)
    .bind(history::encode(&s.status()).map_err(storage)?)
    .execute(db)
    .await
    .map_err(storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

async fn load(
    db: &mut SqliteConnection,
    run: RunId,
) -> Result<Option<(Schedule, Generation)>, Error> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT s.state, p.state FROM current_schedules s
         JOIN planning p ON p.run_id=s.run_id AND p.sequence=s.plan_sequence
         WHERE s.run_id=?",
    )
    .bind(run.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    let Some((state, plan)) = row else {
        return Ok(None);
    };
    let s: Schedule = history::decode(&state).map_err(storage)?;
    let g: Generation = history::decode(&plan).map_err(storage)?;
    if s.run != run
        || g.input.run != run
        || s.project != g.input.project
        || s.plan_sequence != g.sequence
    {
        return Err(Error::Storage);
    }
    Ok(Some((s, g)))
}

async fn held(db: &mut SqliteConnection) -> Result<Vec<Launch>, Error> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT run_id FROM active_leases ORDER BY run_id")
            .fetch_all(&mut *db)
            .await
            .map_err(storage)?;
    let mut list = Vec::new();
    for row in rows {
        let run = RunId::parse(&row).map_err(storage)?;
        let (s, g) = load(db, run).await?.ok_or(Error::Storage)?;
        for t in &s.tasks {
            if let TaskState::Active(lease) = t.state {
                list.push(s.launch(&g, t, lease)?);
            }
        }
    }
    Ok(list)
}

async fn admission<'a>(
    db: &mut SqliteConnection,
    g: &Generation,
    provider: &'a Provider,
    held: &'a [Launch],
) -> Result<Admission<'a>, Error> {
    let current_grants = match planning::guard(db, g).await {
        Ok(()) => true,
        Err(plan::Error::Stale) => false,
        Err(_) => return Err(Error::Storage),
    };
    Ok(Admission {
        provider,
        held,
        current_grants,
        budget: history::capacity(db, g.input.run).await.map_err(storage)?,
    })
}

impl SqliteJournal {
    /// Bind one immutable review snapshot to this run. A new review or a
    /// second enqueue from a stale window cannot supersede the grant.
    pub async fn enqueue(
        &self,
        expected: &Generation,
        requirements: BTreeMap<TaskId, Requirements>,
        stage_confirmed: bool,
    ) -> Result<Schedule, Error> {
        let schedule = Schedule::new(expected, requirements, stage_confirmed)?;
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let saved: Option<String> = sqlx::query_scalar(
            "SELECT state FROM planning WHERE run_id=? ORDER BY sequence DESC LIMIT 1",
        )
        .bind(schedule.run.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?;
        if history::decode::<Generation>(&saved.ok_or(Error::Stale)?).map_err(storage)? != *expected
        {
            return Err(Error::Stale);
        }
        planning::guard(&mut tx, expected)
            .await
            .map_err(|e| match e {
                plan::Error::Stale => Error::Stale,
                _ => Error::Storage,
            })?;
        append(&mut tx, &schedule, None).await?;
        tx.commit().await.map_err(storage)?;
        Ok(schedule)
    }

    /// Show current queue reasons without writing an intent.
    pub async fn schedule(
        &self,
        run: RunId,
        provider: &Provider,
    ) -> Result<Option<Schedule>, Error> {
        let mut tx = self.0.begin().await.map_err(storage)?;
        let Some((mut schedule, g)) = load(&mut tx, run).await? else {
            return Ok(None);
        };
        let held = held(&mut tx).await?;
        let a = admission(&mut tx, &g, provider, &held).await?;
        schedule.project_queue(&g, &a)?;
        tx.commit().await.map_err(storage)?;
        Ok(Some(schedule))
    }

    /// Inspection only. Launch authority is returned once, by reserve.
    pub async fn active(&self) -> Result<Vec<Launch>, Error> {
        let mut tx = self.0.begin().await.map_err(storage)?;
        let result = held(&mut tx).await?;
        tx.commit().await.map_err(storage)?;
        Ok(result)
    }

    /// Serve the least recently admitted project, then its oldest ready run.
    /// The last grant is a durable cursor shared by all runs of that project.
    /// A newcomer joins just ahead of the last recipient at enqueue time.
    /// Permanent priority for new projects would starve an older waiter.
    pub async fn reserve(&self, provider: &Provider) -> Result<Option<Launch>, Error> {
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let held = held(&mut tx).await?;
        let queue: Vec<String> = sqlx::query_scalar(
            "SELECT s.run_id FROM current_schedules s
             JOIN schedules first ON first.run_id=s.run_id AND first.sequence=1
             WHERE json_extract(s.state, '$.state')='Running'
             AND EXISTS (SELECT 1 FROM json_each(s.state, '$.tasks') t
                         WHERE json_type(t.value, '$.state.Queued') IS NOT NULL)
             ORDER BY coalesce((SELECT max(id) FROM schedules grants
                               WHERE grants.project_id=s.project_id AND grants.operation IS NOT NULL),
                               (SELECT max(id) - 1 FROM schedules prior
                                WHERE prior.operation IS NOT NULL AND prior.id < first.id), 0),
                      first.id",
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(storage)?;
        let mut draining = Vec::new();
        for row in queue {
            let run = RunId::parse(&row).map_err(storage)?;
            let (mut schedule, g) = load(&mut tx, run).await?.ok_or(Error::Storage)?;
            if draining.contains(&schedule.project) {
                continue;
            }
            let a = admission(&mut tx, &g, provider, &held).await?;
            match schedule.select(&g, &a)? {
                Selection::Grant(launch) => {
                    append(&mut tx, &schedule, Some(launch.lease.operation)).await?;
                    tx.commit().await.map_err(storage)?;
                    return Ok(Some(*launch));
                }
                Selection::Drain => break,
                Selection::DrainProject => draining.push(schedule.project),
                Selection::Skip => {}
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(None)
    }

    pub async fn control(&self, expected: &Schedule, command: Control) -> Result<(), Error> {
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (mut schedule, _) = load(&mut tx, expected.run).await?.ok_or(Error::Stale)?;
        if expected.sequence != schedule.sequence
            || expected.project != schedule.project
            || expected.plan_sequence != schedule.plan_sequence
        {
            return Err(Error::Stale);
        }
        let budget = history::capacity(&mut tx, schedule.run)
            .await
            .map_err(storage)?;
        schedule.control(command, budget)?;
        append(&mut tx, &schedule, None).await?;
        tx.commit().await.map_err(storage)
    }

    pub async fn observe(
        &self,
        operation: OperationId,
        observation: Observation,
    ) -> Result<(), Error> {
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let run: Option<String> =
            sqlx::query_scalar("SELECT run_id FROM active_leases WHERE operation=?")
                .bind(operation.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        let run = RunId::parse(&run.ok_or(Error::Stale)?).map_err(storage)?;
        let (mut schedule, _) = load(&mut tx, run).await?.ok_or(Error::Storage)?;
        let before = schedule.tasks.clone();
        schedule.observe(operation, observation)?;
        if before != schedule.tasks {
            append(&mut tx, &schedule, None).await?;
        }
        tx.commit().await.map_err(storage)
    }
}
