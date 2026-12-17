//! One composition per scheduler grant. Only an intent that wins the
//! journal comparison can start its next external effect.
use crate::{SqliteJournal, history, scheduler};
use axiom_engine::{
    execution,
    feature::Error,
    ids::{OperationId, RepositoryId, RunId},
    implementation::CommitId,
    parallel::{Pins, Suite},
    planning::{Generation, Task, TaskId},
    scheduler::{Error as ScheduleError, Launch, Observation, Schedule, TaskState},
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

async fn current(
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
        if !launch.may_start() {
            return Err(Error::Stale);
        }
        let run = launch.generation.input.run;
        let operation = launch.lease.operation;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (schedule, generation) = scheduler::load(&mut tx, run)
            .await
            .map_err(storage)?
            .ok_or(Error::Stale)?;
        let task = schedule
            .tasks
            .iter()
            .find(|t| t.operation == Some(operation))
            .ok_or(Error::Stale)?;
        let TaskState::Active(lease) = task.state else {
            return Err(Error::Stale);
        };
        let saved = schedule.launch(&generation, task, lease).map_err(storage)?;
        if lease.cancel_requested
            || lease != launch.lease
            || saved.generation != launch.generation
            || saved.task != launch.task
            || saved.requirements != launch.requirements
        {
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
            inputs: prerequisites(&schedule, &generation, &saved.task)?,
            suite: None,
            phase: Phase::Composing,
        };
        append(&mut tx, 1, &record).await?;
        tx.commit().await.map_err(storage)?;
        Ok(record)
    }

    pub async fn save_integration(&self, before: &Record, after: &Record) -> Result<(), Error> {
        if after.operation != before.operation || after.inputs != before.inputs {
            return Err(Error::Stale);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (revision, saved) = current(&mut tx, before.operation)
            .await?
            .ok_or(Error::Stale)?;
        if saved != *before {
            return Err(Error::Stale);
        }
        let active: Option<(String, bool, bool)> = sqlx::query_as(
            "SELECT run_id,cancel_requested,
                EXISTS(SELECT 1 FROM stale_integration_inputs WHERE operation=?1)
             FROM active_leases WHERE operation=?1",
        )
        .bind(before.operation.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?;
        let (run, cancelled, stale) = active.ok_or(Error::Stale)?;
        if (cancelled || stale) && after.phase != Phase::Failed {
            return Err(Error::Stale);
        }
        match (&before.phase, &after.phase) {
            (Phase::Composing, Phase::Preparing) => {
                let run = RunId::parse(&run).map_err(storage)?;
                validate_suite(&mut tx, run, after).await?;
            }
            (Phase::Composing, Phase::Failed | Phase::Conflict { .. }) if after.suite.is_none() => {
            }
            _ if follows(before, after) => {}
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
    run: RunId,
    record: &Record,
) -> Result<(), Error> {
    let suite = record.suite.as_ref().ok_or(Error::Stale)?;
    let (schedule, generation) = scheduler::load(db, run)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)?;
    let scheduled = schedule
        .tasks
        .iter()
        .find(|t| t.operation == Some(record.operation))
        .ok_or(Error::Stale)?;
    let task = generation
        .plan()
        .and_then(|plan| plan.tasks.iter().find(|t| t.id == scheduled.id))
        .ok_or(Error::Stale)?;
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
        || suite.commands != commands
        || suite.resources.port != scheduled.requirements.port().map_err(storage)?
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

// The only legal return to Preparing adds a successful receipt. An older
// snapshot can therefore never authorize another execution of that command.
fn follows(before: &Record, after: &Record) -> bool {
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
            if after.phase == Passed && !next.passed() {
                return false;
            }
            if after.phase == Preparing
                && (index + 1 >= previous.commands.len()
                    || receipt.exit != Some(0)
                    || receipt.checkout_changed
                    || !previous
                        .copies
                        .get(&previous.commands[index].repository)
                        .is_some_and(|run| run.check_path() == receipt.directory))
            {
                return false;
            }
        }
        _ => return false,
    }
    expected == *next
}

/// A completed command must first save its receipt. A stale dependency can
/// race the final observation, but it can never produce a new valid pass.
pub(super) async fn settle(
    db: &mut SqliteConnection,
    run: RunId,
    operation: OperationId,
    observation: Observation,
) -> Result<Observation, ScheduleError> {
    if matches!(observation, Observation::Unknown | Observation::Running) {
        return Ok(observation);
    }
    let row: Option<(Option<String>, bool)> = sqlx::query_as(
        "SELECT json_extract(i.state,'$.phase'),
            EXISTS(SELECT 1 FROM stale_integration_inputs WHERE operation=?2)
         FROM schedule_pins p LEFT JOIN current_integrations i ON i.operation=?2
         WHERE p.run_id=?1",
    )
    .bind(run.to_string())
    .bind(operation.to_string())
    .fetch_optional(db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    let Some((phase, stale)) = row else {
        return Ok(observation);
    };
    if phase.as_deref() == Some("Checking") {
        return Err(ScheduleError::Stale);
    }
    if observation == Observation::Succeeded {
        if !matches!(phase.as_deref(), Some("Writing" | "Passed")) {
            return Err(ScheduleError::Stale);
        }
        if stale {
            return Ok(Observation::Failed);
        }
    }
    Ok(observation)
}
