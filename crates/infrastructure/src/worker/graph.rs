//! One pinned operation. The scheduler owns eligibility, including cancellation
//! and attempts. The integration record owns the inputs and Git effects.
use super::{Attempt, Step, drive_writer, settle};
use crate::{
    Git, SqliteJournal,
    integration::{Phase, Record},
    parallel::{self, WriterGit},
};
use axiom_engine::{
    execution::{self, WorkerThreads},
    feature::{Error, Feature},
    implementation::{Stage, candidate_is_current},
    parallel::{Contribution, Failure, Pins, Suite},
    planning::Generation,
    scheduler::{Launch, Observation},
};
use std::path::Path;

/// Resolve the complete dependency closure by operation, never by branch tip or
/// completion time. Each writer contributes only to its own repository.
async fn contributions(
    db: &SqliteJournal,
    g: &Generation,
    record: &Record,
    pins: &Pins,
) -> Result<Vec<Contribution>, Error> {
    let plan = g.plan().ok_or(Error::Stale)?;
    if !db.inputs_current(g.input.run, record).await? {
        return Err(Error::InvalidCandidate);
    }
    let mut all = Vec::new();
    let mut prior = Vec::new();
    for (id, &op) in &record.inputs {
        let task = plan
            .tasks
            .iter()
            .find(|t| t.id == *id)
            .ok_or(Error::Stale)?;
        let dep = db.integration(op).await?.ok_or(Error::Stale)?;
        let suite = dep.suite.as_ref().ok_or(Error::Stale)?;
        if let Some(scope) = execution::writer(task) {
            let run = db.worker_run(op).await?.ok_or(Error::Stale)?;
            let work = run.implementation.as_ref().ok_or(Error::Stale)?;
            let candidate = work.candidate.as_ref().ok_or(Error::InvalidCandidate)?;
            if dep.phase != Phase::Writing
                || work.stage != Stage::Passed
                || !execution::permitted_files(&scope.write, &candidate.files)
                || suite
                    .vector
                    .get(&scope.repository)
                    .is_none_or(|sha| sha.as_str() != run.base)
                || !candidate_is_current(&Git, &run).await
            {
                return Err(Error::InvalidCandidate);
            }
            all.push(Contribution {
                task: id.clone(),
                repository: scope.repository,
                candidate: candidate.clone(),
                session: run.binding.clone().ok_or(Error::Uncertain)?,
                run,
            });
        } else if dep.phase != Phase::Passed || !suite.passed() {
            return Err(Error::InvalidCandidate);
        }
        prior.push(dep);
    }
    // A changed verification copy in any ancestor also invalidates the result.
    for dep in prior {
        let mut suite = dep.suite.ok_or(Error::Stale)?;
        let sources: Vec<_> = all
            .iter()
            .filter(|c| dep.inputs.contains_key(&c.task) && suite.pins.contains_key(&c.repository))
            .cloned()
            .collect();
        let scoped = suite.pins.clone();
        if !parallel::current(&mut suite, &scoped, &sources).await {
            return Err(Error::InvalidCandidate);
        }
    }
    all.retain(|c| pins.contains_key(&c.repository));
    Ok(all)
}

pub(super) async fn current(
    db: &SqliteJournal,
    g: &Generation,
    record: &Record,
) -> Result<bool, Error> {
    let mut suite = record.suite.clone().ok_or(Error::Stale)?;
    let pins = suite.pins.clone();
    let items = contributions(db, g, record, &pins).await?;
    Ok(parallel::current(&mut suite, &pins, &items).await)
}

pub(super) async fn verify(
    db: &SqliteJournal,
    g: &Generation,
    record: &Record,
) -> Result<bool, Error> {
    if !current(db, g, record).await? {
        return Ok(false);
    }
    let suite = record.suite.as_ref().ok_or(Error::Stale)?;
    match record.phase {
        Phase::Writing => {
            let run = db.worker_run(record.operation).await?.ok_or(Error::Stale)?;
            Ok(run
                .implementation
                .as_ref()
                .is_some_and(|i| i.stage == Stage::Passed)
                && suite.pins.iter().any(|(id, pin)| {
                    pin.path().is_ok_and(|p| p == run.repository)
                        && suite
                            .vector
                            .get(id)
                            .is_some_and(|sha| sha.as_str() == run.base)
                })
                && candidate_is_current(&Git, &run).await)
        }
        Phase::Passed => Ok(suite.passed()),
        _ => Ok(false),
    }
}

async fn transition(
    db: &SqliteJournal,
    grant: &Launch,
    record: &mut Record,
    phase: Phase,
    suite: Option<Suite>,
) -> Result<(), Error> {
    let mut next = record.clone();
    next.phase = phase;
    if suite.is_some() {
        next.suite = suite;
    }
    db.save_integration(grant, record, &next).await?;
    *record = next;
    Ok(())
}

async fn prepare(
    db: &SqliteJournal,
    launch: &Launch,
    record: &mut Record,
    root: &Path,
    pins: &Pins,
) -> Result<(), Failure> {
    let items = contributions(db, &launch.generation, record, pins).await?;
    let vector = parallel::compose(pins, &items).await?;
    let writer = execution::writer(&launch.task).is_some();
    let commands = if writer {
        vec![]
    } else {
        launch.task.checks.clone()
    };
    let port = launch
        .requirements
        .port()
        .map_err(|_| Error::InvalidInput)?;
    let root = crate::git::canonical(root).await?;
    let suite = Suite::prepare(&root, pins, vector, &items, commands, port)?;
    transition(db, launch, record, Phase::Preparing, Some(suite.clone())).await?;
    parallel::materialize(&suite, pins, &items).await?;
    if writer {
        transition(db, launch, record, Phase::Writing, None).await?;
        return Ok(());
    }
    // Checking is itself the durable intent. Reopening never reruns it.
    let mut suite = suite;
    while suite.evidence.len() < suite.commands.len() {
        transition(db, launch, record, Phase::Checking, None).await?;
        let result = parallel::check_next(&mut suite, pins, &items).await;
        if matches!(result, Err(Failure::Invalid(Error::Uncertain))) {
            // No confirmed foreground exit. Preserve Checking, which also
            // prevents another window from fencing this as prelaunch.
            return Ok(());
        }
        let done = suite.evidence.len() == suite.commands.len();
        // A generated assertion is evaluated on the integrated candidate.
        // Preserve the real exit and output even on a semantic failure.
        let assertion = suite
            .evidence
            .len()
            .checked_sub(1)
            .and_then(|i| suite.commands.get(i))
            .and_then(|check| launch.generation.plan()?.assertions.get(&check.command));
        let phase = if result.is_err()
            || suite.evidence.last().is_none_or(|e| {
                e.exit != Some(0)
                    || e.checkout_changed
                    || assertion.is_some_and(|a| !a.accepts(&e.output))
            }) {
            Phase::Failed
        } else if done && suite.passed() {
            Phase::Passed
        } else {
            Phase::Preparing
        };
        let saved = transition(db, launch, record, phase, Some(suite.clone())).await;
        if saved == Err(Error::Stale) {
            // Cancellation or dependency revocation can win while the check
            // runs. Retain its exact receipt without granting a pass.
            transition(db, launch, record, Phase::Failed, Some(suite)).await?;
            return Err(Error::Stale.into());
        }
        saved?;
        result?;
        if record.phase == Phase::Failed {
            break;
        }
    }
    Ok(())
}

pub(super) async fn drive(
    db: &SqliteJournal,
    grant: &Launch,
    launch: &Launch,
    threads: impl WorkerThreads,
    step: Step<'_>,
    mut pins: Pins,
) -> Result<Observation, Error> {
    let op = launch.lease.operation;
    let mut problem = None;
    let record = match step {
        Step::Start(root) => {
            let mut record = db.begin_integration(grant).await?;
            pins.retain(|id, _| launch.task.scopes.iter().any(|s| s.repository == *id));
            if let Err(failure) = prepare(db, grant, &mut record, root, &pins).await {
                let phase = match failure {
                    Failure::Conflict {
                        repository,
                        left,
                        right,
                    } => Phase::Conflict {
                        repository,
                        left,
                        right,
                    },
                    Failure::Invalid(error) => {
                        problem = Some(error);
                        Phase::Failed
                    }
                };
                if record.phase != Phase::Failed {
                    transition(db, grant, &mut record, phase, None).await?;
                }
            }
            record
        }
        Step::Inspect | Step::Recover => db.integration(op).await?.ok_or(Error::Uncertain)?,
    };
    let observed = match record.phase {
        Phase::Writing => {
            let scope = execution::writer(&launch.task).ok_or(Error::InvalidInput)?;
            let suite = record.suite.as_ref().ok_or(Error::Stale)?;
            let worker = Feature {
                journal: Attempt {
                    db,
                    launch,
                    record: Some(&record),
                },
                git: WriterGit(suite, scope.repository),
                threads,
            };
            return Box::pin(drive_writer(worker, step)).await;
        }
        Phase::Passed => {
            if verify(db, &launch.generation, &record)
                .await
                .unwrap_or(false)
            {
                Observation::Succeeded
            } else {
                Observation::Failed
            }
        }
        Phase::Failed | Phase::Conflict { .. } => Observation::Failed,
        Phase::Preparing | Phase::Composing | Phase::Checking => Observation::Unknown,
    };
    settle(db, launch, observed, problem).await
}
