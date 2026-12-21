//! One composition per scheduler grant. Only an intent that wins the
//! journal comparison can start its next external effect.
use crate::{SqliteJournal, history, scheduler};
use axiom_engine::{
    execution,
    feature::{AgentStatus, Error, Phase as WorkerPhase, Run},
    ids::{OperationId, RepositoryId, RunId},
    implementation::{CommitId, Stage},
    parallel::{Pins, Suite},
    planning::{Generation, Task, TaskId},
    scheduler::{Error as ScheduleError, Launch, Lease, Observation, Schedule, TaskState},
};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub operation: OperationId,
    pub inputs: BTreeMap<TaskId, OperationId>,
    pub suite: Option<Suite>,
    pub phase: Phase,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Phase {
    Composing,
    Preparing,
    Writing,
    Checking,
    Passed,
    Failed,
    Conflict {
        repository: RepositoryId,
        left: CommitId,
        right: CommitId,
    },
}

fn storage<T>(_: T) -> Error {
    Error::Storage
}

pub(super) async fn current(
    db: &mut SqliteConnection,
    operation: OperationId,
) -> Result<Option<(i64, Record)>, Error> {
    let saved: Option<(i64, String)> =
        sqlx::query_as("SELECT revision,state FROM current_integrations WHERE operation=?")
            .bind(operation.to_string())
            .fetch_optional(db)
            .await
            .map_err(storage)?;
    saved
        .map(|(revision, state)| Ok((revision, history::decode(&state).map_err(storage)?)))
        .transpose()
}

async fn append(db: &mut SqliteConnection, revision: i64, record: &Record) -> Result<(), Error> {
    sqlx::query("INSERT INTO integration_steps(operation,revision,state) VALUES (?,?,?)")
        .bind(record.operation.to_string())
        .bind(revision)
        .bind(history::encode(record).map_err(storage)?)
        .execute(db)
        .await
        .map_err(storage)?;
    Ok(())
}

fn prerequisites(
    schedule: &Schedule,
    generation: &Generation,
    task: &Task,
) -> Result<BTreeMap<TaskId, OperationId>, Error> {
    let plan = generation.plan().ok_or(Error::Stale)?;
    let mut inputs = BTreeMap::new();
    let mut pending = task.dependencies.clone();
    while let Some(id) = pending.pop() {
        if inputs.contains_key(&id) {
            continue;
        }
        let operation = schedule
            .tasks
            .iter()
            .find(|t| t.id == id && t.state == TaskState::Succeeded)
            .and_then(|t| t.operation)
            .ok_or(Error::Stale)?;
        let dependency = plan.tasks.iter().find(|t| t.id == id).ok_or(Error::Stale)?;
        pending.extend(dependency.dependencies.iter().cloned());
        inputs.insert(id, operation);
    }
    Ok(inputs)
}

/// A reconstructed active lease may inspect a check, never complete it.
/// Compare the original grant to its durable owner under the append lock.
/// Only cancellation and observation confidence can change while it runs.
async fn active_grant(
    db: &mut SqliteConnection,
    grant: &Launch,
) -> Result<(Schedule, Lease), Error> {
    if !grant.may_start() {
        return Err(Error::Stale);
    }
    let (schedule, generation) = scheduler::load(db, grant.generation.input.run)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)?;
    let task = schedule
        .tasks
        .iter()
        .find(|t| t.operation == Some(grant.lease.operation))
        .ok_or(Error::Stale)?;
    let TaskState::Active(lease) = task.state else {
        return Err(Error::Stale);
    };
    if lease.operation != grant.lease.operation
        || lease.slots != grant.lease.slots
        || lease.provider_capacity != grant.lease.provider_capacity
        || task.requirements != grant.requirements
        || generation != grant.generation
        || generation
            .plan()
            .and_then(|p| p.tasks.iter().find(|t| t.id == task.id))
            != Some(&grant.task)
    {
        return Err(Error::Stale);
    }
    Ok((schedule, lease))
}

impl SqliteJournal {
    pub async fn pins(&self, run: RunId) -> Result<Option<Pins>, Error> {
        let saved: Option<String> =
            sqlx::query_scalar("SELECT state FROM schedule_pins WHERE run_id=?")
                .bind(run.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(storage)?;
        saved
            .map(|s| history::decode(&s).map_err(storage))
            .transpose()
    }

    pub async fn integration(&self, op: OperationId) -> Result<Option<Record>, Error> {
        let mut db = self.pool.acquire().await.map_err(storage)?;
        Ok(current(&mut db, op).await?.map(|(_, record)| record))
    }

    /// Check the journal's input set, never a caller-supplied subset. This
    /// also works after the lease is released, when revalidating evidence.
    pub async fn inputs_current(&self, run: RunId, record: &Record) -> Result<bool, Error> {
        let saved: Option<String> = sqlx::query_scalar(
            "SELECT json_extract(i.state,'$.inputs') FROM current_integrations i
             JOIN schedules g ON g.operation=i.operation
             WHERE g.run_id=? AND i.operation=? AND NOT EXISTS (
                 SELECT 1 FROM stale_integration_inputs WHERE operation=i.operation
             )",
        )
        .bind(run.to_string())
        .bind(record.operation.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?;
        let Some(inputs) = saved else {
            return Ok(false);
        };
        Ok(
            history::decode::<BTreeMap<TaskId, OperationId>>(&inputs).map_err(storage)?
                == record.inputs,
        )
    }

    pub async fn begin_integration(&self, launch: &Launch) -> Result<Record, Error> {
        let run = launch.generation.input.run;
        let operation = launch.lease.operation;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (schedule, lease) = active_grant(&mut tx, launch).await?;
        if lease.cancel_requested || lease != launch.lease {
            return Err(Error::Stale);
        }
        let available: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM schedule_pins WHERE run_id=?1)
             AND NOT EXISTS(SELECT 1 FROM integration_steps WHERE operation=?2)
             AND NOT EXISTS(SELECT 1 FROM worker_steps WHERE operation=?2)",
        )
        .bind(run.to_string())
        .bind(operation.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?;
        if !available {
            return Err(Error::Stale);
        }
        let record = Record {
            operation,
            inputs: prerequisites(&schedule, &launch.generation, &launch.task)?,
            suite: None,
            phase: Phase::Composing,
        };
        append(&mut tx, 1, &record).await?;
        tx.commit().await.map_err(storage)?;
        Ok(record)
    }

    pub async fn save_integration(
        &self,
        grant: &Launch,
        before: &Record,
        after: &Record,
    ) -> Result<(), Error> {
        if grant.lease.operation != before.operation
            || after.operation != before.operation
            || after.inputs != before.inputs
        {
            return Err(Error::Stale);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (schedule, lease) = active_grant(&mut tx, grant).await?;
        let (revision, saved) = current(&mut tx, before.operation)
            .await?
            .ok_or(Error::Stale)?;
        if saved != *before {
            return Err(Error::Stale);
        }
        // Reserving capacity is not permission to start a new external
        // effect after revocation. A transient verifier retry is an explicit
        // operator action, separate from the prior automated grant.
        if matches!(
            after.phase,
            Phase::Preparing | Phase::Writing | Phase::Checking
        ) && grant.generation.plan().is_some_and(|p| p.repair.is_some())
            && schedule
                .tasks
                .iter()
                .any(|t| t.id == grant.task.id && t.attempts == 1)
            && crate::verification::fenced(&mut tx, schedule.run).await?
        {
            return Err(Error::Stale);
        }
        if after.phase != Phase::Failed
            && (lease.cancel_requested
                || prerequisites(&schedule, &grant.generation, &grant.task)? != before.inputs)
        {
            return Err(Error::Stale);
        }
        match (&before.phase, &after.phase) {
            (Phase::Composing, Phase::Preparing) => {
                validate_suite(&mut tx, grant, after).await?;
            }
            (Phase::Composing, Phase::Failed | Phase::Conflict { .. }) if after.suite.is_none() => {
            }
            _ if follows(before, after, grant) => {}
            _ => return Err(Error::Stale),
        }
        append(
            &mut tx,
            revision.checked_add(1).ok_or(Error::Storage)?,
            after,
        )
        .await?;
        tx.commit().await.map_err(storage)
    }
}

async fn validate_suite(
    db: &mut SqliteConnection,
    grant: &Launch,
    record: &Record,
) -> Result<(), Error> {
    let suite = record.suite.as_ref().ok_or(Error::Stale)?;
    let task = &grant.task;
    let run = grant.generation.input.run;
    let data: String = sqlx::query_scalar("SELECT state FROM schedule_pins WHERE run_id=?")
        .bind(run.to_string())
        .fetch_one(db)
        .await
        .map_err(storage)?;
    let pins: Pins = history::decode(&data).map_err(storage)?;
    let commands = if execution::writer(task).is_some() {
        &[][..]
    } else {
        task.checks.as_slice()
    };
    if suite.stale
        || !suite.evidence.is_empty()
        || !suite.verdicts.is_empty()
        || suite.commands != commands
        || suite.resources.port != grant.requirements.port().map_err(storage)?
        || suite.pins.len() != task.scopes.len()
        || task
            .scopes
            .iter()
            .any(|scope| suite.pins.get(&scope.repository) != pins.get(&scope.repository))
        || suite.vector.keys().ne(suite.pins.keys())
        || suite.copies.keys().ne(suite.pins.keys())
        || suite.copies.iter().any(|(id, copy)| {
            copy.base != suite.vector[id].as_str()
                || !suite.pins[id]
                    .path()
                    .is_ok_and(|path| path == copy.repository)
        })
        || suite.sources.iter().any(|(repo, sources)| {
            !suite.pins.contains_key(repo)
                || sources.keys().any(|task| !record.inputs.contains_key(task))
        })
    {
        return Err(Error::Stale);
    }
    Ok(())
}

// Returning to Preparing requires one settled receipt in an unchanged copy. An older
// snapshot can therefore never authorize another execution of that command.
fn follows(before: &Record, after: &Record, grant: &Launch) -> bool {
    use Phase::*;
    let (Some(previous), Some(next)) = (&before.suite, &after.suite) else {
        return false;
    };
    let mut expected = previous.clone();
    if after.phase == Failed {
        expected.stale = next.stale;
    }
    match (&before.phase, &after.phase) {
        (Preparing, Writing) if previous.commands.is_empty() => {}
        (Preparing, Checking) if previous.evidence.len() < previous.commands.len() => {}
        (Preparing, Failed) => {}
        (Checking, Failed) if next.evidence == previous.evidence => {}
        (Checking, Preparing | Passed | Failed) => {
            let index = previous.evidence.len();
            let Some(receipt) = next.evidence.get(index) else {
                return false;
            };
            expected.evidence.push(receipt.clone());
            let Some(plan) = grant.generation.plan() else {
                return false;
            };
            let fixed = plan.repair.is_some();
            if fixed {
                expected.verdicts.push(expected.accepted(index, plan));
            }
            if after.phase == Passed && !next.passed() {
                return false;
            }
            if after.phase == Preparing
                && (index + 1 >= previous.commands.len()
                    || !previous
                        .copies
                        .get(&previous.commands[index].repository)
                        .is_some_and(|run| {
                            receipt.passed_in(run)
                                || (fixed
                                    && !receipt.checkout_changed
                                    && receipt.exit.is_some()
                                    && receipt.directory == run.check_path())
                        }))
            {
                return false;
            }
        }
        _ => return false,
    }
    expected == *next
}

/// Writing authorizes the worker to start. A pass also needs the journalled
/// completion of the exact candidate and detached check in this grant.
async fn validate_writer(
    db: &mut SqliteConnection,
    schedule: &Schedule,
    generation: &Generation,
    record: &Record,
    observation: Observation,
) -> Result<(), ScheduleError> {
    let row: Option<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT w.revision, w.state, prior.state FROM worker_steps w
         LEFT JOIN worker_steps prior ON prior.operation=w.operation AND prior.revision=w.revision-1
         WHERE w.operation=? ORDER BY w.revision DESC LIMIT 1",
    )
    .bind(record.operation.to_string())
    .fetch_optional(db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    let Some((revision, state, prior)) = row else {
        // A preflight may fail before the first checkout intent.
        return if observation == Observation::Succeeded {
            Err(ScheduleError::Stale)
        } else {
            Ok(())
        };
    };
    let mut worker: Run = history::decode(&state).map_err(|_| ScheduleError::Storage)?;
    if worker.revision != revision || revision < 1 {
        return Err(ScheduleError::Storage);
    }
    let work = worker
        .implementation
        .as_ref()
        .ok_or(ScheduleError::Storage)?;
    if matches!(work.stage, Stage::Committing | Stage::Testing)
        || worker.phase == WorkerPhase::Launching
        || (worker.phase == WorkerPhase::Bound
            && worker
                .binding
                .as_ref()
                .is_none_or(|b| b.status == AgentStatus::Running))
    {
        return Err(ScheduleError::Stale);
    }
    if observation != Observation::Succeeded {
        return Ok(());
    }

    let scheduled = schedule
        .tasks
        .iter()
        .find(|t| t.operation == Some(record.operation))
        .ok_or(ScheduleError::Stale)?;
    let task = generation
        .plan()
        .and_then(|p| p.tasks.iter().find(|t| t.id == scheduled.id))
        .ok_or(ScheduleError::Stale)?;
    let scope = execution::writer(task).ok_or(ScheduleError::Stale)?;
    let suite = record.suite.as_ref().ok_or(ScheduleError::Stale)?;
    if !worker.completed()
        || work.stage != Stage::Passed
        || !suite
            .vector
            .get(&scope.repository)
            .is_some_and(|sha| sha.as_str() == worker.base)
        || !suite
            .pins
            .get(&scope.repository)
            .is_some_and(|pin| pin.path().is_ok_and(|p| p == worker.repository))
        || !task
            .checks
            .iter()
            .all(|c| c.repository == scope.repository && c.command == work.request.command)
        || !work
            .candidate
            .as_ref()
            .is_some_and(|c| execution::permitted_files(&scope.write, &c.files))
        || !work.evidence.as_ref().is_some_and(|e| e.passed_in(&worker))
    {
        return Err(ScheduleError::Stale);
    }
    // Only the stage and evidence may have changed since the Testing intent.
    let intent: Run =
        history::decode(&prior.ok_or(ScheduleError::Stale)?).map_err(|_| ScheduleError::Storage)?;
    worker.revision -= 1;
    let work = worker
        .implementation
        .as_mut()
        .ok_or(ScheduleError::Storage)?;
    work.stage = Stage::Testing;
    work.evidence = None;
    if worker != intent {
        return Err(ScheduleError::Stale);
    }
    Ok(())
}

/// A completed command must first save its receipt. A stale dependency can
/// race the final observation, but it can never produce a new valid pass.
pub(super) async fn settle(
    db: &mut SqliteConnection,
    schedule: &Schedule,
    generation: &Generation,
    operation: OperationId,
    observation: Observation,
) -> Result<Observation, ScheduleError> {
    if matches!(observation, Observation::Unknown | Observation::Running) {
        return Ok(observation);
    }
    let row: Option<(Option<String>, bool)> = sqlx::query_as(
        "SELECT i.state,
            EXISTS(SELECT 1 FROM stale_integration_inputs WHERE operation=?2)
         FROM schedule_pins p LEFT JOIN current_integrations i ON i.operation=?2
         WHERE p.run_id=?1",
    )
    .bind(schedule.run.to_string())
    .bind(operation.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    let Some((state, stale)) = row else {
        return Ok(observation);
    };
    let record: Option<Record> = state
        .as_deref()
        .map(history::decode)
        .transpose()
        .map_err(|_| ScheduleError::Storage)?;
    match record {
        Some(record) if record.phase == Phase::Writing => {
            validate_writer(db, schedule, generation, &record, observation).await?;
        }
        Some(record) if record.phase == Phase::Checking => return Err(ScheduleError::Stale),
        Some(record) if record.phase == Phase::Passed => {}
        _ if observation == Observation::Succeeded => return Err(ScheduleError::Stale),
        _ => {}
    }
    if stale && observation == Observation::Succeeded {
        return Ok(Observation::Failed);
    }
    Ok(observation)
}
