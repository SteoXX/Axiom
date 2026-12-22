//! The write lock covers selection, admission and the durable grant only.
//! No checkout inspection, provider call or subprocess runs in a transaction.
use crate::{SqliteJournal, ai_usage, history, integration, parallel, planning, quality};
use axiom_engine::{
    analytics::Role as AiRole,
    clarification::ProjectId,
    ids::{RequestId, RunId},
    linked::Target,
    parallel::Pins,
    planning::{self as plan, Generation, TaskId},
    scheduler::{
        Admission, Control, Error, Launch, Observation, OperationId, Pending, Provider,
        Requirements, Schedule, TaskState,
    },
};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

fn storage<T>(_: T) -> Error {
    Error::Storage
}

enum Event {
    Enqueue,
    Extend,
    Grant(OperationId),
    Control(Control),
    Observe(OperationId, Observation),
    RecoverPrelaunch(OperationId),
    InvalidateWorker(OperationId),
    ExhaustedRetry(OperationId),
}

async fn append(
    db: &mut SqliteConnection,
    s: &Schedule,
    request: RequestId,
    event: Event,
) -> Result<(), Error> {
    // Only the original grant advances the fairness cursor. Later observations
    // reference that same operation and have independent command identities.
    let grant = match event {
        Event::Grant(op) => Some(op.to_string()),
        _ => None,
    };
    let (kind, related) = match event {
        Event::Enqueue => ("Enqueue", None),
        Event::Extend => ("Extend", None),
        Event::Grant(op) => ("Grant", Some(op)),
        Event::Control(Control::Pause) => ("Pause", None),
        Event::Control(Control::Resume) => ("Resume", None),
        Event::Control(Control::Cancel) => ("Cancel", None),
        Event::Control(Control::Retry(ref id)) => (
            "Retry",
            s.tasks
                .iter()
                .find(|t| &t.id == id)
                .and_then(|t| t.operation),
        ),
        Event::Observe(op, observed) => {
            let kind = match observed {
                Observation::Running => "Running",
                Observation::Unknown => "Unknown",
                Observation::Failed => "Failed",
                Observation::Succeeded => "Succeeded",
                Observation::Cancelled => "Cancelled",
            };
            (kind, Some(op))
        }
        Event::RecoverPrelaunch(op) => ("RecoverPrelaunch", Some(op)),
        Event::InvalidateWorker(op) => ("InvalidateWorker", Some(op)),
        Event::ExhaustedRetry(op) => ("ExhaustedRetry", Some(op)),
    };
    // Store one independent copy with the immutable enqueue event. Later
    // observations do not rewrite this evidence or duplicate the path lists.
    let state = if s.sequence == 1 {
        #[derive(serde::Serialize)]
        struct Enqueue<'a> {
            #[serde(flatten)]
            schedule: &'a Schedule,
            approved_scopes: &'a BTreeMap<TaskId, Vec<plan::Scope>>,
        }
        history::encode(&Enqueue {
            schedule: s,
            approved_scopes: s.approved_scopes.as_ref().ok_or(Error::Invalid)?,
        })
    } else {
        history::encode(s)
    }
    .map_err(storage)?;
    if let Some(op) = related
        && let Some(task) = s
            .tasks
            .iter()
            .find(|t| t.operation == Some(op) && t.state == TaskState::Failed)
        && !crate::inspection::failure::handled(db, s, &task.id)
            .await
            .map_err(storage)?
    {
        let attempts = history::run_limits(db, s.run)
            .await
            .map_err(storage)?
            .attempts;
        quality::task_stopped(db, s.run, request, task, attempts)
            .await
            .map_err(storage)?;
    }
    if let Event::Observe(op, observed @ (Observation::Succeeded | Observation::Failed)) = event {
        crate::routing::outcome(db, s.project, op, observed == Observation::Succeeded, None)
            .await
            .map_err(storage)?;
    }
    let result = sqlx::query(
        "INSERT INTO schedules(project_id, run_id, plan_sequence, sequence, operation, state, status,
                               command_id, kind, related_operation)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10
         WHERE ?4 = 1 + (SELECT coalesce(max(sequence),0) FROM schedules WHERE run_id=?2)",
    )
    .bind(s.project.to_string())
    .bind(s.run.to_string())
    .bind(s.plan_sequence)
    .bind(s.sequence)
    .bind(grant)
    .bind(state)
    .bind(history::encode(&s.status()).map_err(storage)?)
    .bind(request.to_string())
    .bind(kind)
    .bind(related.map(|id| id.to_string()))
    .execute(db)
    .await
    .map_err(storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(super) async fn extend(
    db: &mut SqliteConnection,
    schedule: &Schedule,
    request: RequestId,
) -> Result<(), Error> {
    append(db, schedule, request, Event::Extend).await
}

pub(super) async fn load(
    db: &mut SqliteConnection,
    run: RunId,
) -> Result<Option<(Schedule, Generation)>, Error> {
    let row: Option<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT s.state, p.state, json_extract(first.state,'$.approved_scopes')
         FROM current_schedules s
         JOIN schedules first ON first.run_id=s.run_id AND first.sequence=1
         JOIN planning p ON p.run_id=s.run_id AND p.sequence=s.plan_sequence
         WHERE s.run_id=?",
    )
    .bind(run.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(storage)?;
    let Some((state, plan, scopes)) = row else {
        return Ok(None);
    };
    let mut s: Schedule = history::decode(&state).map_err(storage)?;
    s.approved_scopes = scopes
        .as_deref()
        .map(history::decode)
        .transpose()
        .map_err(storage)?;
    let mut g: Generation = history::decode(&plan).map_err(storage)?;
    if s.run != run
        || g.input.run != run
        || s.project != g.input.project
        || s.plan_sequence != g.sequence
    {
        return Err(Error::Storage);
    }
    crate::repair::project(db, &mut s, &mut g).await?;
    Ok(Some((s, g)))
}

/// Called inside the same write transaction as expiry or revocation.
pub(super) async fn pause_automated(db: &mut SqliteConnection, run: RunId) -> Result<(), Error> {
    if let Some((mut schedule, g)) = load(db, run).await?
        // A settled, terminal verification has no queued effects. Preserve
        // its diagnosis and allow a safe, explicit transient recheck.
        && !(g.plan().is_some_and(|p| p.repair.is_some())
            && schedule.tasks.last().is_some_and(|t|t.state==TaskState::Failed)
            && schedule.status()==axiom_engine::history::Status::Failed)
        && schedule.state == axiom_engine::scheduler::State::Running
        && schedule.status() != axiom_engine::history::Status::Finished
    {
        let budget = history::capacity(db, run).await.map_err(storage)?;
        schedule.control(Control::Pause, budget)?;
        append(
            db,
            &schedule,
            RequestId::new(),
            Event::Control(Control::Pause),
        )
        .await?;
    }
    Ok(())
}

async fn checked_snapshot(
    db: &mut SqliteConnection,
    expected: &Schedule,
) -> Result<Schedule, Error> {
    let (saved, _) = load(db, expected.run).await?.ok_or(Error::Stale)?;
    if saved.sequence != expected.sequence
        || saved.project != expected.project
        || saved.plan_sequence != expected.plan_sequence
    {
        return Err(Error::Stale);
    }
    Ok(saved)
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
                let mut launch = s.launch(&g, t, lease)?;
                crate::routing::restore(db, &mut launch, s.derived.contains_key(&t.id))
                    .await
                    .map_err(storage)?;
                list.push(launch);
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
) -> Result<(Admission<'a>, axiom_engine::analytics::UsagePolicy), Error> {
    let current_grants = match planning::guard(db, g).await {
        Ok(()) => true,
        Err(plan::Error::Stale) => false,
        Err(_) => return Err(Error::Storage),
    };
    let limits = history::run_limits(db, g.input.run)
        .await
        .map_err(storage)?;
    let budget = history::capacity_with_limits(db, &limits)
        .await
        .map_err(storage)?;
    Ok((
        Admission {
            provider,
            held,
            current_grants,
            budget,
        },
        limits.ai,
    ))
}

async fn usage_denials(
    db: &mut SqliteConnection,
    schedule: &Schedule,
    generation: &Generation,
    policy: axiom_engine::analytics::UsagePolicy,
) -> Result<BTreeSet<TaskId>, Error> {
    let a = ai_usage::read(db, schedule.run, policy)
        .await
        .map_err(storage)?;
    let mut denied = BTreeSet::new();
    let plan = generation.plan().ok_or(Error::Storage)?;
    for (task, scheduled) in plan.tasks.iter().zip(&schedule.tasks) {
        if matches!(scheduled.state, TaskState::Queued(_))
            && axiom_engine::execution::writer(task).is_some()
        {
            let role = if plan.repair.is_some() || schedule.derived.contains_key(&task.id) {
                AiRole::Repair
            } else {
                AiRole::Worker
            };
            if !a.allows(role, 1)
                || (a.caps_prompt()
                    && !a.allows_prompt(
                        axiom_engine::execution::minimum_prompt_bytes(generation, task).ok(),
                    ))
            {
                denied.insert(task.id.clone());
            }
        }
    }
    Ok(denied)
}

async fn queued(db: &mut SqliteConnection) -> Result<Vec<(RunId, (i64, i64))>, Error> {
    let queue: Vec<(String, i64, i64)> = sqlx::query_as(
        "WITH candidates AS (
           SELECT s.run_id,s.project_id,first.id AS original,
             coalesce((SELECT max(id)-1 FROM schedules prior
                       WHERE prior.operation IS NOT NULL AND prior.id<first.id),0) AS arrival
           FROM current_schedules s
           JOIN schedules first ON first.run_id=s.run_id AND first.sequence=1
           WHERE json_extract(s.state,'$.state')='Running'
           AND EXISTS (SELECT 1 FROM json_each(s.state,'$.tasks') t
                       WHERE json_type(t.value,'$.state.Queued') IS NOT NULL)
        )
        SELECT c.run_id,coalesce((SELECT max(id) FROM schedules g
               WHERE g.run_id=c.run_id AND g.operation IS NOT NULL),c.arrival),c.original
        FROM candidates c
        ORDER BY coalesce((SELECT max(id) FROM schedules g
                           WHERE g.project_id=c.project_id AND g.operation IS NOT NULL),
                          c.arrival),c.original",
    )
    .fetch_all(db)
    .await
    .map_err(storage)?;
    queue
        .into_iter()
        .map(|(run, rank, first)| Ok((RunId::parse(&run).map_err(storage)?, (rank, first))))
        .collect()
}

enum Scan {
    Current,
    BeforeStart(Option<ProjectId>),
}

pub(super) fn initial_repair_revision(
    g: &Generation,
    schedule: &Schedule,
) -> Result<Option<i64>, Error> {
    if g.plan().is_some_and(|p| {
        p.repair.is_some() && p.disposition == plan::review::Disposition::Automatic
    }) && schedule
        .tasks
        .first()
        .is_some_and(|task| task.attempts == 0)
    {
        Ok(Some(
            g.workspace
                .as_ref()
                .ok_or(Error::Storage)?
                .settings
                .revision,
        ))
    } else {
        Ok(None)
    }
}

async fn project_queue(
    db: &mut SqliteConnection,
    provider: &Provider,
    scan: Scan,
) -> Result<Vec<Pending>, Error> {
    let held = held(db).await?;
    let mut queue = Vec::new();
    for (run, rank) in queued(db).await? {
        let (schedule, g) = load(db, run).await?.ok_or(Error::Storage)?;
        let (mut a, policy) = admission(db, &g, provider, &held).await?;
        if g.plan().is_some_and(|p| p.repair.is_some())
            && crate::verification::needs_grant(&schedule, &g)
            && crate::verification::fenced(db, run)
                .await
                .map_err(storage)?
        {
            a.current_grants = false;
        }
        // A temporary settings edit expires the initial automatic grant,
        // even after restoring the old values. Never suppress inspection or
        // an already-authorized candidate's deterministic verifier.
        if let Some(revision) = initial_repair_revision(&g, &schedule)? {
            let limits = crate::inspection::Limits::read(db, run)
                .await
                .map_err(storage)?;
            a.current_grants &= limits.permits_automatic_repair(revision);
        }
        if let Scan::BeforeStart(owner) = scan {
            a.budget.global -= 1;
            a.budget.project -= i64::from(owner == Some(schedule.project));
        }
        let denied = usage_denials(db, &schedule, &g, policy).await?;
        let mut pending = Pending::new(schedule, g, rank, &a)?;
        pending.block_usage(&denied);
        queue.push(pending);
    }
    Pending::prioritize(&mut queue)?;
    Ok(queue)
}

/// Called after recording the tentative legacy start. A denied start rolls
/// its complete transaction back, including settings consumption. Never
/// count a reservation a second time when an existing feature advances.
pub(super) async fn allows_start(
    db: &mut SqliteConnection,
    run: RunId,
    provider: &Provider,
) -> Result<bool, Error> {
    if crate::coordination::paused(db).await? {
        return Ok(false);
    }
    if !provider.controlled {
        return Ok(true);
    }
    let (owner,previous):(Option<String>,Option<String>)=sqlx::query_as(
        "SELECT project_id,(SELECT json_extract(status,'$') FROM progress WHERE run_id=?1 ORDER BY revision DESC LIMIT 1 OFFSET 1)
         FROM requests JOIN runs USING(request_id) WHERE run_id=?1"
    ).bind(run.to_string()).fetch_one(&mut *db).await.map_err(storage)?;
    if previous.as_deref() == Some("Active") {
        return Ok(true);
    }
    let owner = owner
        .as_deref()
        .map(ProjectId::parse)
        .transpose()
        .map_err(storage)?;
    let queue = project_queue(db, provider, Scan::BeforeStart(owner)).await?;
    Ok(!queue.iter().any(|row| row.displaced_by_start(owner)))
}

pub(super) async fn enqueue_pinned(
    db: &mut SqliteConnection,
    request: RequestId,
    schedule: &Schedule,
    pins: Option<Pins>,
) -> Result<(), Error> {
    append(db, schedule, request, Event::Enqueue).await?;
    if let Some(pins) = pins {
        sqlx::query("INSERT INTO schedule_pins(run_id, state) VALUES (?, ?)")
            .bind(schedule.run.to_string())
            .bind(history::encode(&pins).map_err(storage)?)
            .execute(db)
            .await
            .map_err(storage)?;
    }
    Ok(())
}

async fn check_enqueue(db: &mut SqliteConnection, expected: &Generation) -> Result<(), Error> {
    let saved: Option<String> = sqlx::query_scalar(
        "SELECT state FROM planning WHERE run_id=? ORDER BY sequence DESC LIMIT 1",
    )
    .bind(expected.input.run.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(storage)?;
    if history::decode::<Generation>(&saved.ok_or(Error::Stale)?).map_err(storage)? != *expected {
        return Err(Error::Stale);
    }
    planning::guard(db, expected).await.map_err(|e| match e {
        plan::Error::Stale => Error::Stale,
        _ => Error::Storage,
    })
}

async fn retire_retries(
    db: &mut SqliteConnection,
    schedule: &mut Schedule,
    attempts: u16,
) -> Result<(), Error> {
    while let Some(op) = schedule.retire_exhausted_retry(attempts)? {
        append(db, schedule, RequestId::new(), Event::ExhaustedRetry(op)).await?;
    }
    Ok(())
}

/// A settings edit can revoke queued retries even while a driver is paused
/// or offline. Do not rely on a polling interval to observe the tighter cap.
pub(super) async fn apply_attempt_limits(
    db: &mut SqliteConnection,
    project: Option<ProjectId>,
) -> Result<(), Error> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT run_id FROM current_schedules s
         WHERE (?1 IS NULL OR project_id=?1)
           AND EXISTS (SELECT 1 FROM json_each(s.state,'$.tasks') t
                       WHERE json_type(t.value,'$.state.Queued') IS NOT NULL
                         AND json_extract(t.value,'$.attempts') > 0)",
    )
    .bind(project.map(|id| id.to_string()))
    .fetch_all(&mut *db)
    .await
    .map_err(storage)?;
    for id in rows {
        let run = RunId::parse(&id).map_err(storage)?;
        let (mut schedule, _) = load(db, run).await?.ok_or(Error::Storage)?;
        let limit = history::run_limits(db, run)
            .await
            .map_err(storage)?
            .attempts;
        retire_retries(db, &mut schedule, limit).await?;
    }
    Ok(())
}

impl SqliteJournal {
    /// Bind one immutable review snapshot to this run. A new review or a
    /// second enqueue from a stale window cannot supersede the grant.
    pub async fn enqueue(
        &self,
        request: RequestId,
        expected: &Generation,
        requirements: BTreeMap<TaskId, Requirements>,
        stage_confirmed: bool,
    ) -> Result<Schedule, Error> {
        let schedule = Schedule::new(expected, requirements, stage_confirmed)?;
        if expected.workspace.as_ref().is_some_and(|w| {
            w.registrations
                .iter()
                .any(|r| r.registration.profile.is_some())
        }) {
            return Err(Error::Unapproved);
        }
        self.enqueue_schedule(request, expected, schedule, None)
            .await
    }

    /// Pin exactly the local repositories touched by the reviewed graph.
    /// Authenticate the supplied paths before reading Git, then compare the
    /// same generation and grants again inside the enqueue transaction.
    pub async fn enqueue_local(
        &self,
        request: RequestId,
        expected: &Generation,
        requirements: BTreeMap<TaskId, Requirements>,
        stage_confirmed: bool,
    ) -> Result<Schedule, Error> {
        let schedule = Schedule::new(expected, requirements, stage_confirmed)?;
        let workspace = expected.workspace.as_ref().ok_or(Error::Unapproved)?;
        let tasks = &expected.plan().ok_or(Error::Unapproved)?.tasks;
        if !expected.complete_profile()
            || !axiom_engine::execution::supported(expected)
            || tasks.iter().any(|t| t.target != Target::Local)
        {
            return Err(Error::Invalid);
        }
        let mut tx = self.pool.begin().await.map_err(storage)?;
        check_enqueue(&mut tx, expected).await?;
        tx.commit().await.map_err(storage)?;

        let repositories: BTreeSet<_> = tasks
            .iter()
            .flat_map(|t| t.scopes.iter().map(|s| s.repository))
            .collect();
        let mut pins = Pins::new();
        for id in repositories {
            let repo = workspace
                .registrations
                .iter()
                .find(|r| r.id == id)
                .ok_or(Error::Invalid)?;
            let pin = parallel::pin(repo).await.map_err(|_| Error::Worker)?;
            if let Some(profile) = &repo.registration.profile {
                let paths = tasks
                    .iter()
                    .flat_map(|t| &t.scopes)
                    .filter(|s| s.repository == id)
                    .flat_map(|s| s.write.iter().cloned())
                    .collect::<Vec<_>>();
                let criteria = tasks
                    .iter()
                    .filter(|t| !expected.plan().unwrap().supplemental(&t.id))
                    .flat_map(|t| &t.checks)
                    .filter(|c| c.repository == id)
                    .map(|c| c.command.clone())
                    .collect::<Vec<_>>();
                let input = axiom_engine::checks::Selection {
                    paths: &paths,
                    criteria: &expected.input.criteria,
                    criterion_commands: &criteria,
                    ..Default::default()
                };
                crate::check_profiles::preflight(
                    pin.path().map_err(|_| Error::Invalid)?,
                    profile,
                    &input,
                )
                .await
                .map_err(|_| Error::Worker)?;
            }
            pins.insert(id, pin);
        }
        self.enqueue_schedule(request, expected, schedule, Some(pins))
            .await
    }

    async fn enqueue_schedule(
        &self,
        request: RequestId,
        expected: &Generation,
        schedule: Schedule,
        pins: Option<Pins>,
    ) -> Result<Schedule, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        check_enqueue(&mut tx, expected).await?;
        if let Some(operation) = expected.plan().and_then(|p| p.repair) {
            let Some(pins) = &pins else {
                return Err(Error::Unapproved);
            };
            let (repo, base): (String, String) = sqlx::query_as(
                "SELECT p.repository_id, p.base FROM functional_probes p
                 JOIN functional_repairs r USING(operation) WHERE r.run_id=? AND p.operation=?",
            )
            .bind(schedule.run.to_string())
            .bind(operation.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?
            .ok_or(Error::Stale)?;
            if pins.len() != 1
                || !pins
                    .iter()
                    .any(|(id, pin)| id.to_string() == repo && pin.base.as_str() == base)
            {
                return Err(Error::Stale);
            }
        }
        crate::automation::enqueue(&mut tx, self.automation.as_deref(), expected, request).await?;
        enqueue_pinned(&mut tx, request, &schedule, pins).await?;
        self.record_input(&mut tx, schedule.run)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(schedule)
    }

    /// Show current queue reasons without writing an intent.
    pub async fn schedule(
        &self,
        run: RunId,
        provider: &Provider,
    ) -> Result<Option<Schedule>, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let Some((mut schedule, g)) = load(&mut tx, run).await? else {
            return Ok(None);
        };
        if let Some(row) = project_queue(&mut tx, provider, Scan::Current)
            .await?
            .into_iter()
            .find(|row| row.schedule.run == run)
        {
            schedule = row.schedule;
        } else {
            let held = held(&mut tx).await?;
            let (a, policy) = admission(&mut tx, &g, provider, &held).await?;
            let denied = usage_denials(&mut tx, &schedule, &g, policy).await?;
            let mut pending = Pending::new(schedule, g, (0, 0), &a)?;
            pending.block_usage(&denied);
            schedule = pending.schedule;
        }
        tx.commit().await.map_err(storage)?;
        Ok(Some(schedule))
    }

    /// Inspection only. Launch authority is returned once, by reserve.
    pub async fn active(&self) -> Result<Vec<Launch>, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let result = held(&mut tx).await?;
        tx.commit().await.map_err(storage)?;
        Ok(result)
    }

    /// No intent is written here. A second connection can release the last
    /// blocking reservation between reserve() and this read, so ready work
    /// must keep the driver awake as well.
    pub async fn waiting_for_capacity(&self, provider: &Provider) -> Result<bool, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let held = held(&mut tx).await?;
        for (run, _) in queued(&mut tx).await? {
            let (schedule, g) = load(&mut tx, run).await?.ok_or(Error::Storage)?;
            let (a, policy) = admission(&mut tx, &g, provider, &held).await?;
            let denied = usage_denials(&mut tx, &schedule, &g, policy).await?;
            let mut pending = Pending::new(schedule, g, (0, 0), &a)?;
            pending.block_usage(&denied);
            if pending.schedule.waiting_for_capacity(&a) {
                tx.commit().await.map_err(storage)?;
                return Ok(true);
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(false)
    }

    /// Serve the least recently admitted project, then its oldest ready run.
    /// The last grant is a durable cursor shared by all runs of that project.
    /// A newcomer joins just ahead of the last recipient at enqueue time.
    /// Permanent priority for new projects would starve an older waiter.
    pub async fn reserve(&self, provider: &Provider) -> Result<Option<Launch>, Error> {
        self.reserve_next(provider, false).await
    }

    /// The only offline extension is a previously authorized deterministic
    /// check on the composed vector. It has no provider identity or writes.
    pub async fn reserve_delivery_check(&self) -> Result<Option<Launch>, Error> {
        let checks = Provider {
            capabilities: [plan::Capability::Read, plan::Capability::Check].into(),
            ..Provider::local(u16::MAX)
        };
        self.reserve_next(&checks, true).await
    }

    async fn reserve_next(
        &self,
        provider: &Provider,
        checks_only: bool,
    ) -> Result<Option<Launch>, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if crate::coordination::paused(&mut tx).await? {
            tx.commit().await.map_err(storage)?;
            return Ok(None);
        }
        self.pause_orphaned_automation(&mut tx).await?;
        let mut queue = project_queue(&mut tx, provider, Scan::Current).await?;
        if checks_only {
            queue.retain(|row| {
                row.schedule.tasks.iter().any(|task| {
                    task.state == TaskState::Queued(None) && row.schedule.standalone_check(&task.id)
                })
            });
        }
        // Never let an earlier grant hide a stop later in the rotation.
        for row in &mut queue {
            let limit = row.attempt_limit();
            retire_retries(&mut tx, &mut row.schedule, limit).await?;
        }
        for mut row in queue {
            if let Some(mut launch) = row.grant(provider)? {
                if checks_only
                    && (!row.schedule.standalone_check(&launch.task.id)
                        || launch.task.target != Target::Local
                        || launch.task.role != plan::Role::Verifier
                        || launch.task.checks.is_empty()
                        || launch
                            .task
                            .scopes
                            .iter()
                            .any(|scope| !scope.write.is_empty())
                        || launch.requirements.delegation
                            != axiom_engine::scheduler::Delegation::None)
                {
                    return Err(Error::Invalid);
                }
                let fix = row.schedule.derived.contains_key(&launch.task.id);
                if axiom_engine::execution::writer(&launch.task).is_some()
                    && let Some(decision) = launch
                        .generation
                        .routing(axiom_engine::profiles::Slot::Worker, fix)
                        .map_err(storage)?
                {
                    if launch.task.target != decision.request.target {
                        return Err(Error::Invalid);
                    }
                    let decision = crate::routing::admitted(
                        decision.for_task(&launch.task),
                        &launch.generation,
                        provider,
                        launch.lease.slots.try_into().map_err(storage)?,
                    )
                    .map_err(storage)?;
                    let point = axiom_engine::routing::Point::Worker {
                        operation: launch.lease.operation,
                        task: launch.task.id.clone(),
                        fix,
                    };
                    crate::routing::record(&mut tx, &launch.generation, point, &decision)
                        .await
                        .map_err(storage)?;
                    launch.routing = Some(Box::new(decision));
                }
                append(
                    &mut tx,
                    &row.schedule,
                    RequestId::new(),
                    Event::Grant(launch.lease.operation),
                )
                .await?;
                tx.commit().await.map_err(storage)?;
                return Ok(Some(launch));
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(None)
    }

    /// Revoke the controller grant and stop new assignments atomically.
    /// A concurrent grant or observation makes the displayed schedule stale.
    pub async fn pause_product(
        &self,
        product: &axiom_engine::product::Product,
        expected: Option<&Schedule>,
    ) -> Result<(), axiom_engine::product::Error> {
        use axiom_engine::product::{Error, build::Phase};
        if !product.execution()?.can_pause() {
            return Err(Error::Denied);
        }
        let next = product.transition(|b| {
            b.phase = Phase::Paused;
            b.automatic = false;
        })?;
        self.set_product_control(&next, expected, Control::Pause)
            .await
    }

    /// Inspection can detach a cancelled batch after all leases settled.
    /// No relaunch is implied. Never reset a repair or retry budget here.
    pub async fn release_cancelled_product(
        &self,
        product: &axiom_engine::product::Product,
        expected: &Schedule,
    ) -> Result<(), axiom_engine::product::Error> {
        use axiom_engine::{
            product::{Error, build::Phase},
            scheduler::State,
        };
        let b = product.execution()?;
        if b.active != Some(expected.run)
            || b.pending.is_some()
            || !matches!(b.phase, Phase::Working | Phase::Paused | Phase::Blocked)
        {
            return Err(Error::Denied);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let mut schedule = checked_snapshot(&mut tx, expected)
            .await
            .map_err(|_| Error::Stale)?;
        if schedule.state != State::Cancelled
            || sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM review_events WHERE run_id=?1
                    UNION ALL SELECT 1 FROM active_leases WHERE run_id=?1
                    UNION ALL SELECT 1 FROM budget_decisions WHERE run_id=?1)",
            )
            .bind(schedule.run.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| Error::Storage)?
        {
            return Err(Error::Denied);
        }
        // Only a completely unstarted batch can be detached. Preserve every
        // earlier success, failure and retry counter on the original schedule.
        let started = schedule
            .tasks
            .iter()
            .any(|t| t.attempts != 0 || t.operation.is_some() || t.state != TaskState::Cancelled);
        if started {
            schedule
                .hold_cancelled_product()
                .map_err(|_| Error::Denied)?;
            append(
                &mut tx,
                &schedule,
                RequestId::new(),
                Event::Control(Control::Pause),
            )
            .await
            .map_err(|_| Error::Storage)?;
        }
        let next = product.transition(|b| {
            b.phase = Phase::Paused;
            if !started {
                b.active = None;
                b.batch.clear();
            }
            b.automatic = false;
            b.fault = None;
        })?;
        crate::product::append(&mut tx, &next).await?;
        tx.commit().await.map_err(|_| Error::Storage)
    }

    /// The caller must have explicitly authorized resumption of the displayed
    /// product. A later pause in Pipeline wins even before the controller wakes.
    pub async fn resume_product(
        &self,
        next: &axiom_engine::product::Product,
        expected: Option<&Schedule>,
    ) -> Result<(), axiom_engine::product::Error> {
        use axiom_engine::product::{Error, build::Phase};
        let build = next.execution()?;
        if !matches!(
            (build.phase, build.active),
            (Phase::Working, Some(_)) | (Phase::Ready, None)
        ) && !(build.phase == Phase::Reviewing
            && expected.is_some_and(Schedule::finished_while_paused))
        {
            return Err(Error::Denied);
        }
        self.set_product_control(next, expected, Control::Resume)
            .await
    }

    async fn set_product_control(
        &self,
        next: &axiom_engine::product::Product,
        expected: Option<&Schedule>,
        control: Control,
    ) -> Result<(), axiom_engine::product::Error> {
        use axiom_engine::{history::Status, product::Error, scheduler::State};
        if next.execution()?.active != expected.map(|s| s.run) {
            return Err(Error::Denied);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        if control == Control::Resume
            && crate::coordination::paused(&mut tx)
                .await
                .map_err(|_| Error::Storage)?
        {
            return Err(Error::Denied);
        }
        crate::product::append(&mut tx, next).await?;
        if let Some(expected) = expected {
            let mut s = checked_snapshot(&mut tx, expected)
                .await
                .map_err(|_| Error::Stale)?;
            if matches!(
                (&control, s.state),
                (Control::Pause, State::Running) | (Control::Resume, State::Paused)
            ) && s.status() != Status::Finished
            {
                let budget = history::capacity(&mut tx, s.run)
                    .await
                    .map_err(|_| Error::Storage)?;
                s.control(control.clone(), budget)
                    .map_err(|_| Error::Denied)?;
                append(&mut tx, &s, RequestId::new(), Event::Control(control))
                    .await
                    .map_err(|_| Error::Storage)?;
            }
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }

    pub async fn control(
        &self,
        request: RequestId,
        expected: &Schedule,
        command: Control,
    ) -> Result<(), Error> {
        if let Control::Retry(id) = &command
            && let Some(view) = self.verification(expected.run).await.map_err(storage)?
            && view.task.as_ref() == Some(id)
            && (view.sequence != expected.sequence || !view.can_retry)
        {
            return Err(Error::Limit);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let mut schedule = checked_snapshot(&mut tx, expected).await?;
        if command == Control::Resume
            && crate::verification::fenced(&mut tx, schedule.run)
                .await
                .map_err(storage)?
        {
            let (_, g) = load(&mut tx, schedule.run).await?.ok_or(Error::Stale)?;
            if crate::verification::needs_grant(&schedule, &g) {
                return Err(Error::Unapproved);
            }
        }
        // An invalidated original writer cannot restart the plan while a
        // review is pending or bypass the reviewer's repair reservation.
        if matches!(command, Control::Retry(_))
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM review_events WHERE run_id=?)",
            )
            .bind(schedule.run.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(storage)?
        {
            return Err(Error::Limit);
        }
        let budget = history::capacity(&mut tx, schedule.run)
            .await
            .map_err(storage)?;
        // A live cap may have tightened since the failure. Persist its
        // decision even when retry is denied, preserving the failed task.
        if let Control::Retry(id) = &command
            && schedule.state != axiom_engine::scheduler::State::Cancelled
            && let Some(task) = schedule
                .tasks
                .iter()
                .find(|t| t.id == *id && t.state == TaskState::Failed)
            && quality::task_stopped(&mut tx, schedule.run, request, task, budget.attempts)
                .await
                .map_err(storage)?
        {
            tx.commit().await.map_err(storage)?;
            return Err(Error::Limit);
        }
        schedule.control(command.clone(), budget)?;
        crate::automation::interrupt(&mut tx, schedule.run).await?;
        append(&mut tx, &schedule, request, Event::Control(command)).await?;
        self.record_input(&mut tx, schedule.run)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)
    }

    pub async fn observe(
        &self,
        operation: OperationId,
        observation: Observation,
    ) -> Result<(), Error> {
        let mut tx = self
            .pool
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
        let (mut schedule, generation) = load(&mut tx, run).await?.ok_or(Error::Storage)?;
        let before = schedule.tasks.clone();
        let outcome =
            integration::settle(&mut tx, &schedule, &generation, operation, observation).await?;
        // The observer may examine a settled failed verifier. No writer
        // failure or unknown operation inherits that permission.
        let verifier = outcome == Observation::Failed
            && generation.plan().is_some_and(|p| {
                p.repair.is_some()
                    && p.tasks
                        .last()
                        .is_some_and(|t| axiom_engine::execution::writer(t).is_none())
            })
            && schedule
                .tasks
                .last()
                .is_some_and(|t| t.operation == Some(operation));
        let stop = !verifier && !matches!(outcome, Observation::Running | Observation::Succeeded);
        if stop {
            self.fence_automation(run);
        }
        schedule.observe(operation, outcome)?;
        if before != schedule.tasks {
            append(
                &mut tx,
                &schedule,
                RequestId::new(),
                Event::Observe(operation, outcome),
            )
            .await?;
        }
        // A newly reserved lease already reads as unknown. Even if its
        // task snapshot is unchanged, end automation under this write lock.
        if stop {
            self.pause_orphaned_automation(&mut tx).await?;
        }
        tx.commit().await.map_err(storage)?;
        if outcome != observation {
            return Err(Error::Stale);
        }
        Ok(())
    }

    /// No provider launch was journalled, or the launch was proven absent.
    /// Worker appends require an active lease under SQLite's same write lock.
    /// Thus a concurrent launch either wins first or is permanently fenced.
    pub async fn recover_prelaunch(
        &self,
        request: RequestId,
        operation: OperationId,
    ) -> Result<bool, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let changed = fence(&mut tx, request, operation).await?;
        tx.commit().await.map_err(storage)?;
        Ok(changed)
    }

    /// One operator gesture may see several interrupted workers. Validate
    /// that original schedule once and fence the exact attempts atomically.
    pub async fn reconcile_prelaunch(
        &self,
        request: RequestId,
        expected: &Schedule,
        operations: &[OperationId],
    ) -> Result<Vec<OperationId>, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let saved = checked_snapshot(&mut tx, expected).await?;
        let mut recovered = Vec::new();
        for &op in operations {
            if !saved
                .tasks
                .iter()
                .any(|t| matches!(t.state,TaskState::Active(l) if l.operation==op))
            {
                return Err(Error::Stale);
            }
            if fence(&mut tx, request, op).await? {
                recovered.push(op);
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(recovered)
    }

    /// The caller has rechecked this exact successful operation and found
    /// its checkout stale. Preserve the earlier evidence in the journal.
    pub async fn invalidate_worker(&self, run: RunId, operation: OperationId) -> Result<(), Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        // A sealed local delivery has deliberately advanced the source ref.
        // Its evidence is historical and cannot be requeued as a failed task.
        if sqlx::query_scalar::<_, bool>(concat!(
            "WITH deliveries AS (",
            include_str!("product_deliveries.sql"),
            ") SELECT EXISTS(SELECT 1 FROM deliveries WHERE run_id=?)"
        ))
        .bind(run.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?
        {
            return Err(Error::Stale);
        }
        let (mut schedule, _) = load(&mut tx, run).await?.ok_or(Error::Stale)?;
        let request = RequestId::new();
        schedule.invalidate_worker(operation)?;
        append(
            &mut tx,
            &schedule,
            request,
            Event::InvalidateWorker(operation),
        )
        .await?;
        // Inputs include every transitive prerequisite. Keep other branches
        // valid and retain the original evidence for each revoked attempt.
        let descendants: Vec<String> = sqlx::query_scalar(
            "SELECT i.operation FROM current_integrations i
             JOIN schedules g ON g.operation=i.operation
             WHERE g.run_id=? AND EXISTS(
                 SELECT 1 FROM json_each(i.state,'$.inputs') input WHERE input.value=?
             ) ORDER BY g.id",
        )
        .bind(run.to_string())
        .bind(operation.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(storage)?;
        for descendant in descendants {
            let op = OperationId::parse(&descendant).map_err(storage)?;
            if schedule
                .tasks
                .iter()
                .any(|t| t.operation == Some(op) && t.state == TaskState::Succeeded)
            {
                schedule.invalidate_worker(op)?;
                append(&mut tx, &schedule, request, Event::InvalidateWorker(op)).await?;
            }
        }
        tx.commit().await.map_err(storage)
    }
}

async fn fence(
    db: &mut SqliteConnection,
    request: RequestId,
    operation: OperationId,
) -> Result<bool, Error> {
    let safe: Option<(String, bool)> = sqlx::query_as(
        "SELECT run_id, cancel_requested FROM active_leases
             WHERE operation=?1 AND NOT EXISTS (
                 SELECT 1 FROM current_integrations WHERE operation=?1
                 AND coalesce(json_extract(state,'$.phase'),'') NOT IN ('Composing','Preparing','Writing')
             ) AND (
                NOT EXISTS (SELECT 1 FROM worker_steps WHERE operation=?1)
                OR (SELECT json_extract(state,'$.phase') FROM worker_steps
                    WHERE operation=?1 ORDER BY revision DESC LIMIT 1)
                    IN ('Preparing','Prepared','Registering','Registered','Collision','Rejected')
             )",
    )
    .bind(operation.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(storage)?;
    let Some((id, cancelled)) = safe else {
        return Ok(false);
    };
    let run = RunId::parse(&id).map_err(storage)?;
    let (mut schedule, _) = load(db, run).await?.ok_or(Error::Storage)?;
    schedule.observe(
        operation,
        if cancelled {
            Observation::Cancelled
        } else {
            Observation::Failed
        },
    )?;
    append(db, &schedule, request, Event::RecoverPrelaunch(operation)).await?;
    Ok(true)
}
