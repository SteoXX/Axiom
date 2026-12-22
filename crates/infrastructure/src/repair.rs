//! Schedule extensions share the reviewer's write lock and rollback boundary.
//! The immutable planning row remains the source of every worker permission.
use crate::{history, planning, scheduler};
use axiom_engine::{
    feature::Error,
    ids::{RequestId, RunId},
    inspection::Finding,
    planning::{Generation, TaskId},
    scheduler::{Error as ScheduleError, Extension, RepairEvidence, Schedule},
};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use std::collections::BTreeSet;

fn failure(error: ScheduleError) -> Error {
    match error {
        ScheduleError::Storage => Error::Storage,
        ScheduleError::Stale | ScheduleError::Unapproved => Error::Stale,
        ScheduleError::RepairTooLarge => Error::RepairTooLarge,
        ScheduleError::Limit => Error::Provider(axiom_engine::clarification::Error::Limit),
        _ => Error::InvalidInput,
    }
}

pub(super) async fn project(
    db: &mut SqliteConnection,
    schedule: &mut Schedule,
    generation: &mut Generation,
) -> Result<(), ScheduleError> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT state FROM schedule_extensions WHERE run_id=? AND sequence<=? ORDER BY sequence",
    )
    .bind(schedule.run.to_string())
    .bind(schedule.sequence)
    .fetch_all(db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    for state in rows {
        let extension: Extension = history::decode(&state).map_err(|_| ScheduleError::Storage)?;
        extension.project(schedule, generation)?;
    }
    let tasks = &generation.plan().ok_or(ScheduleError::Storage)?.tasks;
    if tasks
        .iter()
        .map(|t| &t.id)
        .ne(schedule.tasks.iter().map(|t| &t.id))
    {
        return Err(ScheduleError::Storage);
    }
    Ok(())
}

pub(super) async fn append(
    db: &mut Transaction<'_, Sqlite>,
    request: RequestId,
    findings: &[Finding],
    evidence: RepairEvidence<'_>,
    root: &std::path::Path,
) -> Result<(), Error> {
    extend(
        db,
        evidence.candidate.run,
        evidence.candidate.sequence,
        request,
        Some(root),
        |s, g| Extension::repair(s, g, findings, evidence),
    )
    .await
}

pub(super) async fn verify(
    db: &mut Transaction<'_, Sqlite>,
    run: RunId,
    expected_sequence: i64,
    request: RequestId,
    missing: &BTreeSet<TaskId>,
) -> Result<(), Error> {
    extend(db, run, expected_sequence, request, None, |_, _| {
        Extension::verify(missing)
    })
    .await
}

pub(super) async fn extend(
    db: &mut SqliteConnection,
    run: RunId,
    expected_sequence: i64,
    request: RequestId,
    root: Option<&std::path::Path>,
    build: impl FnOnce(&Schedule, &Generation) -> Result<Extension, ScheduleError>,
) -> Result<(), Error> {
    let (mut schedule, mut generation) = scheduler::load(db, run)
        .await
        .map_err(failure)?
        .ok_or(Error::Stale)?;
    let pinned: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM schedule_pins WHERE run_id=?)")
            .bind(run.to_string())
            .fetch_one(&mut *db)
            .await
            .map_err(|_| Error::Storage)?;
    if schedule.sequence != expected_sequence || !pinned {
        return Err(Error::Stale);
    }
    planning::guard(db, &generation)
        .await
        .map_err(|_| Error::Stale)?;
    let extension = build(&schedule, &generation).map_err(failure)?;
    let prior_tasks = schedule.tasks.len();
    extension
        .enqueue(&mut schedule, &mut generation, root)
        .map_err(failure)?;
    let writers = generation
        .plan()
        .ok_or(Error::Storage)?
        .tasks
        .iter()
        .skip(prior_tasks)
        .filter(|task| axiom_engine::execution::writer(task).is_some())
        .collect::<Vec<_>>();
    if !writers.is_empty() {
        let root = root.ok_or(Error::InvalidInput)?;
        let a = crate::ai_usage::current(db, run)
            .await
            .map_err(|_| Error::Storage)?;
        if !a.allows(axiom_engine::analytics::Role::Repair, writers.len() as u64)
            || (a.caps_prompt()
                && writers.iter().any(|task| {
                    !a.allows_prompt(
                        axiom_engine::execution::correction_prompt_bound(&generation, task, root)
                            .ok(),
                    )
                }))
        {
            return Err(failure(ScheduleError::Limit));
        }
    }
    scheduler::extend(db, &schedule, request)
        .await
        .map_err(failure)?;
    sqlx::query("INSERT INTO schedule_extensions(run_id,sequence,state) VALUES(?,?,?)")
        .bind(run.to_string())
        .bind(schedule.sequence)
        .bind(history::encode(&extension).map_err(|_| Error::Storage)?)
        .execute(db)
        .await
        .map_err(|_| Error::Storage)?;
    Ok(())
}
