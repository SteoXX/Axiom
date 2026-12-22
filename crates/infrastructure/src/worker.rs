//! The schedule owns capacity. These rows own only the external effects of
//! one attempt. Reusing the standalone feature history would count it twice.
pub(crate) mod graph;
use crate::{Git, SqliteJournal, git, integration::Record};
use axiom_engine::{
    catalog::Target,
    clarification::Error as ProviderError,
    execution::{self, WorkerThreads, permitted_files},
    feature::{Error, Feature, Journal, Phase, Run, Worktrees},
    ids::{RequestId, RunId},
    implementation::{CandidateOps, Stage, candidate_is_current},
    planning::{Error as PlanError, Generation, Task},
    scheduler::{Error as ScheduleError, Launch, Observation, OperationId},
};
use std::path::Path;

fn journal_error(error: ScheduleError) -> Error {
    match error {
        ScheduleError::Paused => Error::Busy,
        ScheduleError::Stale => Error::Stale,
        ScheduleError::Storage => Error::Storage,
        ScheduleError::Offline => Error::Provider(ProviderError::Unavailable),
        ScheduleError::Profile => Error::Provider(ProviderError::ProjectAmbiguous),
        ScheduleError::RepairTooLarge => Error::RepairTooLarge,
        ScheduleError::Limit => Error::Provider(ProviderError::Limit),
        ScheduleError::Worker | ScheduleError::Unconfirmed => Error::Uncertain,
        ScheduleError::Invalid | ScheduleError::Confirmation | ScheduleError::Unapproved => {
            Error::InvalidInput
        }
    }
}

struct Attempt<'a> {
    db: &'a SqliteJournal,
    launch: &'a Launch,
    record: Option<&'a Record>,
}

impl SqliteJournal {
    /// Refresh terminal evidence without contacting the provider. Preserve
    /// the original result, but never restore a stale grant automatically.
    pub async fn revalidate_worker(&self, id: RunId, op: OperationId) -> Result<bool, Error> {
        let result = self.verify_worker_evidence(id, op).await;
        if !matches!(result, Ok(true)) {
            // A missing base or unreadable checkout is no longer evidence of a
            // pass. Keep the specific diagnostic once the revocation commits.
            self.invalidate_worker(id, op)
                .await
                .map_err(journal_error)?;
        }
        result
    }

    async fn verify_worker_evidence(&self, id: RunId, op: OperationId) -> Result<bool, Error> {
        // A correction's inputs can include earlier corrections and
        // detached checks, which are absent from the immutable approval.
        let mut tx = self.pool.begin().await.map_err(|_| Error::Storage)?;
        let (_, g) = crate::scheduler::load(&mut tx, id)
            .await
            .map_err(journal_error)?
            .ok_or(Error::Stale)?;
        tx.commit().await.map_err(|_| Error::Storage)?;
        let valid = if let Some(record) = self.integration(op).await? {
            graph::verify(self, &g, &record).await?
        } else {
            let (task, _) = execution::local_writer(&g).ok_or(Error::Stale)?;
            let run = self.worker_run(op).await?.ok_or(Error::Stale)?;
            let work = run.implementation.as_ref().ok_or(Error::Stale)?;
            work.stage == Stage::Passed
                && match check_base(&g, task, &run).await {
                    Ok(()) => candidate_is_current(&Git, &run).await,
                    Err(Error::InvalidCandidate) => false,
                    Err(error) => return Err(error),
                }
        };
        if !valid {
            return Ok(false);
        }
        // The worker receipt outlives its grant. Restoring a deleted branch
        // cannot turn a previously revoked receipt back into a valid pass.
        // A catalog edit can retire a command without moving a Git ref.
        // Check the planning grants and operation in one read snapshot.
        let mut tx = self.pool.begin().await.map_err(|_| Error::Storage)?;
        crate::planning::guard(&mut tx, &g)
            .await
            .map_err(|error| match error {
                PlanError::Stale => Error::Stale,
                _ => Error::Storage,
            })?;
        let granted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM current_schedules s, json_each(s.state,'$.tasks') t
             WHERE s.run_id=? AND json_extract(t.value,'$.operation')=?
             AND json_extract(t.value,'$.state')='Succeeded')",
        )
        .bind(id.to_string())
        .bind(op.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        tx.commit().await.map_err(|_| Error::Storage)?;
        granted.then_some(true).ok_or(Error::Stale)
    }

    pub async fn worker_run(&self, operation: OperationId) -> Result<Option<Run>, Error> {
        let row: Option<(i64,String)> = sqlx::query_as(
            "SELECT revision,state FROM worker_steps WHERE operation=? ORDER BY revision DESC LIMIT 1")
            .bind(operation.to_string()).fetch_optional(&self.pool).await.map_err(|_| Error::Storage)?;
        tokio::task::spawn_blocking(move || {
            row.map(|(revision, state)| {
                let run: Run = serde_json::from_str(&state).map_err(|_| Error::Storage)?;
                if run.revision != revision {
                    return Err(Error::Storage);
                }
                Ok(run)
            })
            .transpose()
        })
        .await
        .map_err(|_| Error::Storage)?
    }
}

async fn check_base(g: &Generation, expected: &Task, run: &Run) -> Result<(), Error> {
    let (task, repo) = execution::local_writer(g).ok_or(Error::Stale)?;
    if task != expected || repo.target != Target::Local(run.repository.clone()) {
        return Err(Error::Stale);
    }
    let base = git::line(
        &run.repository,
        &[
            "rev-parse",
            "--verify",
            "--end-of-options",
            &format!("refs/heads/{}^{{commit}}", repo.base),
        ],
    )
    .await?;
    if base != run.base {
        return Err(Error::InvalidCandidate);
    }
    Ok(())
}

impl Attempt<'_> {
    async fn validate(&self, run: &Run) -> Result<(), Error> {
        let Some(record) = self.record else {
            return check_base(&self.launch.generation, &self.launch.task, run).await;
        };
        let scope = execution::writer(&self.launch.task).ok_or(Error::InvalidInput)?;
        let suite = record.suite.as_ref().ok_or(Error::Stale)?;
        if suite
            .vector
            .get(&scope.repository)
            .is_none_or(|sha| sha.as_str() != run.base)
            || suite
                .pins
                .get(&scope.repository)
                .ok_or(Error::Destination)?
                .path()?
                != run.repository
            || !graph::current(self.db, &self.launch.generation, record).await?
        {
            return Err(Error::InvalidCandidate);
        }
        Ok(())
    }
}

impl Journal for Attempt<'_> {
    async fn current(&self) -> Result<Option<Run>, Error> {
        self.db.worker_run(self.launch.lease.operation).await
    }

    async fn append(&self, next: &Run) -> Result<(), Error> {
        let stage = next
            .implementation
            .as_ref()
            .ok_or(Error::InvalidInput)?
            .stage;
        let preparing_provider = matches!(
            next.phase,
            Phase::Preparing | Phase::Registering | Phase::Launching
        );
        let intent = preparing_provider || matches!(stage, Stage::Committing | Stage::Testing);
        if intent {
            self.validate(next).await?;
        }
        if next.phase == Phase::Launching
            && let Some(record) = self.record
        {
            graph::check_replacement(self.db, self.launch, record).await?;
        }
        if stage == Stage::Testing {
            let files = &next
                .implementation
                .as_ref()
                .and_then(|i| i.candidate.as_ref())
                .ok_or(Error::InvalidCandidate)?
                .files;
            let scope = execution::writer(&self.launch.task).ok_or(Error::InvalidInput)?;
            if !permitted_files(&scope.write, files) {
                return Err(Error::InvalidCandidate);
            }
        }
        let snapshot = next.clone();
        let data = tokio::task::spawn_blocking(move || serde_json::to_string(&snapshot))
            .await
            .map_err(|_| Error::Storage)?
            .map_err(|_| Error::Storage)?;
        let mut tx = self
            .db
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        if next.phase == Phase::Preparing {
            let limits = crate::history::run_limits(&mut tx, self.launch.generation.input.run)
                .await
                .map_err(|_| Error::Storage)?;
            if !limits.ai.allows_prompt(next.prompt_bytes) {
                return Err(Error::Provider(ProviderError::Limit));
            }
        }
        if next.phase == Phase::Launching {
            let run = self.launch.generation.input.run;
            let a = crate::ai_usage::current(&mut tx, run)
                .await
                .map_err(|_| Error::Storage)?;
            let role: String = sqlx::query_scalar(
                "SELECT json_quote(role) FROM ai_reservations WHERE run_id=? AND operation=?",
            )
            .bind(run.to_string())
            .bind(self.launch.lease.operation.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| Error::Storage)?;
            let role = serde_json::from_str(&role).map_err(|_| Error::Storage)?;
            if !a.allows(role, 0) || !a.allows_prompt(next.prompt_bytes) {
                return Err(Error::Provider(ProviderError::Limit));
            }
        }
        let result=sqlx::query(
            "INSERT INTO worker_steps(operation,revision,state)
             SELECT ?1,?2,?3 FROM active_leases
             WHERE operation=?1 AND run_id=?4 AND (?5=0 OR cancel_requested=0)
             AND (?5=0 OR NOT EXISTS (SELECT 1 FROM stale_integration_inputs WHERE operation=?1))
             AND ?2=1+(SELECT coalesce(max(revision),0) FROM worker_steps WHERE operation=?1)
             AND (?2=1 OR EXISTS(SELECT 1 FROM worker_steps WHERE operation=?1 AND revision=?2-1 AND json_extract(state,'$.id')=?6))")
            .bind(self.launch.lease.operation.to_string()).bind(next.revision).bind(data)
            .bind(self.launch.generation.input.run.to_string()).bind(intent).bind(next.id.to_string())
            .execute(&mut *tx).await.map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        if intent
            && self
                .launch
                .generation
                .plan()
                .is_some_and(|p| p.repair.is_some())
        {
            self.db
                .check_verification_owner(&mut tx, &self.launch.generation)
                .await?;
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }
}

/// One transition for a headless client. Only the owner of the newly returned
/// grant may call Start. Other clients can inspect the original operation.
pub enum Step<'a> {
    Start(&'a Path),
    Inspect,
    Recover,
}

pub async fn drive(
    db: &SqliteJournal,
    launch: &Launch,
    threads: impl WorkerThreads,
    step: Step<'_>,
) -> Result<Observation, Error> {
    let result = drive_step(db, launch, threads, step).await;
    // Some errors precede settlement, including failure to open its
    // transaction. Withdraw the grant even when no observation was written.
    if result.is_err() {
        db.interrupt_automation(launch.generation.input.run).await?;
    }
    result
}

async fn drive_step(
    db: &SqliteJournal,
    launch: &Launch,
    threads: impl WorkerThreads,
    step: Step<'_>,
) -> Result<Observation, Error> {
    if matches!(step, Step::Start(_)) && !launch.may_start() {
        return Err(Error::Stale);
    }
    // Never let a stale client substitute a command, a different registration
    // or a changed graph under an otherwise valid lease.
    let saved = db
        .active()
        .await
        .map_err(journal_error)?
        .into_iter()
        .find(|l| l.lease.operation == launch.lease.operation)
        .ok_or(Error::Stale)?;
    if !saved.evidence_valid()
        || saved.generation != launch.generation
        || saved.task != launch.task
        || saved.routing != launch.routing
        || saved.requirements != launch.requirements
        || saved.lease.provider_capacity != launch.lease.provider_capacity
        || saved.lease.slots != launch.lease.slots
    {
        return Err(Error::Stale);
    }
    let threads = match step {
        Step::Start(_) => threads.for_grant(launch),
        // Follow the recorded policy, never a caller's start capability.
        // The reconstructed lease carries no start or provider identity.
        Step::Inspect | Step::Recover => threads.for_grant(&saved),
    }?;
    let grant = launch;
    let launch = &saved;
    // Cancel and launch intents serialize in the same database. Once
    // cancellation wins, a worker without a launch intent cannot obtain one.
    if launch.lease.cancel_requested
        && db
            .recover_prelaunch(RequestId::new(), launch.lease.operation)
            .await
            .map_err(journal_error)?
    {
        return Ok(Observation::Cancelled);
    }
    if let Some(pins) = db.pins(launch.generation.input.run).await? {
        return graph::drive(db, grant, launch, threads, step, pins).await;
    }
    let worker = Feature {
        journal: Attempt {
            db,
            launch,
            record: None,
        },
        git: Git,
        threads,
    };
    drive_writer(worker, step).await
}

async fn drive_writer<G: Worktrees + CandidateOps>(
    worker: Feature<Attempt<'_>, G, impl WorkerThreads>,
    step: Step<'_>,
) -> Result<Observation, Error> {
    let launch = worker.journal.launch;
    let db = worker.journal.db;
    // A failed observation leaves the worker's outcome unresolved. Persist
    // the conservative lease state before returning the original error.
    let (observed, problem) = match step {
        Step::Start(root) => {
            if worker.journal.current().await?.is_some() {
                return Err(Error::Stale);
            }
            let started = match worker.journal.record {
                Some(record) => {
                    execution::start_pinned(
                        &worker,
                        launch,
                        root,
                        record.suite.as_ref().ok_or(Error::Storage)?,
                    )
                    .await
                }
                None => execution::start(&worker, launch, root).await,
            };
            match started {
                Ok(_) => (Observation::Running, None),
                Err(error @ (Error::Stale | Error::Storage)) => (Observation::Unknown, Some(error)),
                Err(error) => match worker.journal.current().await?.map(|r| r.phase) {
                    Some(Phase::Launching | Phase::Bound | Phase::Registering) => {
                        (Observation::Unknown, Some(error))
                    }
                    // No provider launch is outstanding. Preserve the reason
                    // for a failed preflight or a confirmed rejection.
                    _ => (Observation::Failed, Some(error)),
                },
            }
        }
        Step::Inspect | Step::Recover => match execution::follow(
            &worker,
            launch.lease.cancel_requested,
            matches!(step, Step::Inspect),
        )
        .await
        {
            Ok(Observation::Succeeded) => {
                let run = worker.journal.current().await?.ok_or(Error::Uncertain)?;
                match worker.journal.validate(&run).await {
                    Ok(()) => (Observation::Succeeded, None),
                    // The provider and foreground check have both stopped.
                    // A missing base invalidates the result and releases the slot.
                    Err(error) => (Observation::Failed, Some(error)),
                }
            }
            Ok(Observation::Unknown) if matches!(step, Step::Recover) => {
                let run = worker.journal.current().await?.ok_or(Error::Uncertain)?;
                match recovery_candidate(&worker, &run).await {
                    Ok(()) => (Observation::Unknown, None),
                    Err(error) => (Observation::Failed, Some(error)),
                }
            }
            Ok(outcome) => (outcome, None),
            Err(
                error @ (Error::InvalidCandidate
                | Error::PatchTooLarge
                | Error::UnsupportedPatch
                | Error::NoChanges
                | Error::TestUnavailable
                | Error::Git),
            ) if worker.journal.current().await?.is_some_and(|r| {
                r.completed()
                    && r.implementation
                        .is_some_and(|i| !matches!(i.stage, Stage::Testing | Stage::Committing))
            }) =>
            {
                (
                    Observation::Failed,
                    matches!(
                        error,
                        Error::Git | Error::UnsupportedPatch | Error::PatchTooLarge
                    )
                    .then_some(error),
                )
            }
            Err(error) => (Observation::Unknown, Some(error)),
        },
    };
    settle(db, launch, observed, problem).await
}

async fn recovery_candidate<G: Worktrees + CandidateOps>(
    worker: &Feature<Attempt<'_>, G, impl WorkerThreads>,
    run: &Run,
) -> Result<(), Error> {
    let stage = run.implementation.as_ref().ok_or(Error::Stale)?.stage;
    if !run.completed() || !matches!(stage, Stage::Worker | Stage::Committed) {
        return Ok(());
    }
    worker.git.verify(run).await?;
    worker.journal.validate(run).await?;
    if stage == Stage::Worker && git::head(&run.path).await? != run.base {
        return Err(Error::InvalidCandidate);
    }
    Ok(())
}

async fn settle(
    db: &SqliteJournal,
    launch: &Launch,
    observed: Observation,
    problem: Option<Error>,
) -> Result<Observation, Error> {
    if !matches!(observed, Observation::Running if !launch.lease.unknown) {
        db.observe(launch.lease.operation, observed)
            .await
            .map_err(journal_error)?;
    }
    problem.map_or(Ok(observed), Err)
}
