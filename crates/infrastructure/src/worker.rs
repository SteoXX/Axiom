//! The schedule owns capacity. These rows own only the external effects of
//! one attempt. Reusing the standalone feature history would count it twice.
use crate::{Git, SqliteJournal, git};
use axiom_engine::{
    catalog::Target,
    clarification::Error as ProviderError,
    execution::{self, WorkerThreads, permitted_files},
    feature::{Error, Feature, Journal, Phase, Run},
    ids::{RequestId, RunId},
    implementation::{Stage, candidate_is_current},
    planning::{Generation, Task},
    scheduler::{Error as ScheduleError, Launch, Observation, OperationId, TaskState},
};
use std::path::Path;

fn journal_error(error: ScheduleError) -> Error {
    match error {
        ScheduleError::Stale => Error::Stale,
        ScheduleError::Storage => Error::Storage,
        ScheduleError::Offline => Error::Provider(ProviderError::Unavailable),
        ScheduleError::Profile => Error::Provider(ProviderError::ProjectAmbiguous),
        ScheduleError::Limit => Error::Provider(ProviderError::Limit),
        ScheduleError::Worker => Error::Uncertain,
        ScheduleError::Invalid | ScheduleError::Confirmation | ScheduleError::Unapproved => {
            Error::InvalidInput
        }
    }
}

struct Attempt<'a> {
    db: &'a SqliteJournal,
    launch: &'a Launch,
}

impl SqliteJournal {
    /// Refresh terminal evidence without contacting the provider. Preserve
    /// the original result, but never restore a stale grant automatically.
    pub async fn revalidate_worker(&self, id: RunId, op: OperationId) -> Result<bool, Error> {
        let (schedule, g) = {
            let mut db = self.pool.acquire().await.map_err(|_| Error::Storage)?;
            crate::scheduler::load(&mut db, id)
                .await
                .map_err(journal_error)?
                .ok_or(Error::Stale)?
        };
        // A route refusal says nothing about the evidence. Keep the saved
        // outcome untouched and do not inspect a local checkout.
        if !g.has_local_bindings() {
            return Err(Error::InvalidInput);
        }
        if !schedule
            .tasks
            .iter()
            .any(|t| t.operation == Some(op) && t.state == TaskState::Succeeded)
        {
            return Err(Error::Stale);
        }
        let result = self.verify_worker_evidence(&g, op).await;
        if !matches!(result, Ok(true)) {
            // A missing base or unreadable checkout is no longer evidence of a
            // pass. Keep the specific diagnostic once the revocation commits.
            self.invalidate_worker(id, op)
                .await
                .map_err(journal_error)?;
        }
        result
    }

    async fn verify_worker_evidence(&self, g: &Generation, op: OperationId) -> Result<bool, Error> {
        let id = g.input.run;
        let (task, _) = execution::local_writer(g).ok_or(Error::Stale)?;
        let run = self.worker_run(op).await?.ok_or(Error::Stale)?;
        let work = run.implementation.as_ref().ok_or(Error::Stale)?;
        let valid = work.stage == Stage::Passed
            && match check_base(g, task, &run).await {
                Ok(()) => candidate_is_current(&Git, &run).await,
                Err(Error::InvalidCandidate) => false,
                Err(error) => return Err(error),
            };
        if !valid {
            return Ok(false);
        }
        // The worker receipt outlives its grant. Restoring a deleted branch
        // cannot turn a previously revoked receipt back into a valid pass.
        let granted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM current_schedules s, json_each(s.state,'$.tasks') t
             WHERE s.run_id=? AND json_extract(t.value,'$.operation')=?
             AND json_extract(t.value,'$.state')='Succeeded')",
        )
        .bind(id.to_string())
        .bind(op.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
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
        let intent = matches!(
            next.phase,
            Phase::Preparing | Phase::Registering | Phase::Launching
        ) || matches!(stage, Stage::Committing | Stage::Testing);
        if intent {
            check_base(&self.launch.generation, &self.launch.task, next).await?;
        }
        if stage == Stage::Testing {
            let files = &next
                .implementation
                .as_ref()
                .and_then(|i| i.candidate.as_ref())
                .ok_or(Error::InvalidCandidate)?
                .files;
            if !permitted_files(&self.launch.task.scopes[0].write, files) {
                return Err(Error::InvalidCandidate);
            }
        }
        let snapshot = next.clone();
        let data = tokio::task::spawn_blocking(move || serde_json::to_string(&snapshot))
            .await
            .map_err(|_| Error::Storage)?
            .map_err(|_| Error::Storage)?;
        let result=sqlx::query(
            "INSERT INTO worker_steps(operation,revision,state)
             SELECT ?1,?2,?3 FROM active_leases
             WHERE operation=?1 AND run_id=?4 AND (?5=0 OR cancel_requested=0)
             AND ?2=1+(SELECT coalesce(max(revision),0) FROM worker_steps WHERE operation=?1)
             AND (?2=1 OR EXISTS(SELECT 1 FROM worker_steps WHERE operation=?1 AND revision=?2-1 AND json_extract(state,'$.id')=?6))")
            .bind(self.launch.lease.operation.to_string()).bind(next.revision).bind(data)
            .bind(self.launch.generation.input.run.to_string()).bind(intent).bind(next.id.to_string())
            .execute(&self.db.pool).await.map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

/// One transition for a headless client. Only the owner of the newly returned
/// grant may call Start. Other clients can inspect the original operation.
pub enum Step<'a> {
    Start(&'a Path),
    Inspect,
}

pub async fn drive(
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
    if !saved.generation.has_local_bindings() {
        return Err(Error::InvalidInput);
    }
    if saved.generation != launch.generation
        || saved.task != launch.task
        || saved.requirements != launch.requirements
        || saved.lease.provider_capacity != launch.lease.provider_capacity
        || saved.lease.slots != launch.lease.slots
    {
        return Err(Error::Stale);
    }
    let threads = match step {
        Step::Start(_) => threads.for_grant(launch),
        Step::Inspect => threads,
    };
    let launch = &saved;
    let worker = Feature {
        journal: Attempt { db, launch },
        git: Git,
        threads,
    };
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
    // A failed observation leaves the worker's outcome unresolved. Persist
    // the conservative lease state before returning the original error.
    let (observed, problem) = match step {
        Step::Start(root) => {
            if worker.journal.current().await?.is_some() {
                return Err(Error::Stale);
            }
            match execution::start(&worker, launch, root).await {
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
        Step::Inspect => match execution::follow(&worker, launch.lease.cancel_requested).await {
            Ok(Observation::Succeeded) => {
                let run = worker.journal.current().await?.ok_or(Error::Uncertain)?;
                match check_base(&launch.generation, &launch.task, &run).await {
                    Ok(()) => (Observation::Succeeded, None),
                    // The provider and foreground check have both stopped.
                    // A missing base invalidates the result and releases the slot.
                    Err(error) => (Observation::Failed, Some(error)),
                }
            }
            Ok(outcome) => (outcome, None),
            Err(
                error @ (Error::InvalidCandidate
                | Error::NoChanges
                | Error::TestUnavailable
                | Error::Git),
            ) if worker.journal.current().await?.is_some_and(|r| {
                r.completed()
                    && r.implementation
                        .is_some_and(|i| !matches!(i.stage, Stage::Testing | Stage::Committing))
            }) =>
            {
                (Observation::Failed, (error == Error::Git).then_some(error))
            }
            Err(error) => (Observation::Unknown, Some(error)),
        },
    };
    if !matches!(observed, Observation::Unknown if launch.lease.unknown)
        && !matches!(observed, Observation::Running if !launch.lease.unknown)
    {
        db.observe(launch.lease.operation, observed)
            .await
            .map_err(journal_error)?;
    }
    problem.map_or(Ok(observed), Err)
}
