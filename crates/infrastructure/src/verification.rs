//! A fixed M10 graph has one approved writer and one terminal verifier.
//! Recover only this unambiguous ownership case, before independent review.
use crate::{
    SqliteJournal, history,
    inspection::{self, Limits},
    integration::{Phase, Record},
    planning, quality, repair, scheduler, worker,
};
pub use axiom_engine::verification::{FailedVerification, Failure, ResultKind};
use axiom_engine::{
    clarification::ProjectId,
    execution,
    feature::Error,
    ids::{OperationId, RequestId, RunId},
    implementation::{CommitId, Stage as Step},
    planning::{Generation, TaskId},
    profiles::{Billing, Slot},
    quality::{ProblemId, RepairOutcome},
    scheduler::{Extension, Schedule, State, TaskState},
    verification::classify,
};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

mod evidence;
use evidence::Diagnosis;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Worker,
    WorkerComplete,
    TaskCheck,
    Integrated,
    Failed,
    CorrectionPlanned,
    Correcting,
    Review,
    Intervention,
    Exhausted,
    Ready,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Block {
    Budget,
    ProfileBudget,
    Revoked,
    Expired,
    Stale,
    Policy,
    Evidence,
    Paused,
    Cancelled,
    Context,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Check {
    pub criterion: Option<String>,
    pub command: String,
    pub evidence: Option<axiom_engine::implementation::Evidence>,
    pub attempts: Option<u16>,
    pub result: ResultKind,
    pub claim: Option<axiom_engine::defects::WorkerDisposition>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recovery {
    pub run: RunId,
    pub project: ProjectId,
    pub sequence: i64,
    pub operation: Option<OperationId>,
    pub task: Option<TaskId>,
    pub sha: Option<CommitId>,
    pub stage: Stage,
    pub checks: Vec<Check>,
    pub can_authorize: bool,
    pub can_retry: bool,
    pub cycles: u16,
    pub cycle_limit: u16,
    pub attempts: u16,
    pub attempt_limit: u16,
    pub failure: Option<Failure>,
    pub blocked: Option<Block>,
    pub write_scope: Vec<String>,
}

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl Recovery {
    pub fn needs_decision(&self) -> bool {
        self.can_authorize || self.can_retry
    }

    pub fn receipt(&self) -> Option<FailedVerification> {
        Some(FailedVerification {
            run: self.run,
            sequence: self.sequence,
            operation: self.operation?,
        })
    }
}

// Explicit transient rechecks have already spent their first attempt.
// They do not inherit an expired grant or start another worker.
pub(super) fn needs_grant(s: &Schedule, g: &Generation) -> bool {
    g.plan().is_some_and(|p| {
        s.tasks.iter().zip(&p.tasks).any(|(t, plan)| {
            matches!(t.state, TaskState::Queued(_))
                && (t.attempts == 0 || execution::writer(plan).is_some())
        })
    })
}

pub(super) async fn fenced(db: &mut SqliteConnection, run: RunId) -> Result<bool, Error> {
    // An ordinary resume can never restore an expired corrective queue.
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM verification_grants JOIN feature_automation USING(run_id)
      WHERE run_id=? AND state IN ('Stopped','Revoked') AND NOT EXISTS
      (SELECT 1 FROM review_events WHERE run_id=verification_grants.run_id))",
    )
    .bind(run.to_string())
    .fetch_one(db)
    .await
    .map_err(storage)
}

pub(super) async fn policy(
    db: &mut SqliteConnection,
    g: &Generation,
) -> Result<Option<Block>, Error> {
    let settings = &g.workspace.as_ref().ok_or(Error::Stale)?.settings;
    let limits = Limits::read(db, g.input.run).await?;
    if limits.cycles == 0 || limits.attempts == 0 {
        return Ok(Some(Block::Budget));
    }
    let profiles = crate::profiles::read(db, g.input.project)
        .await
        .map_err(storage)?;
    let routing = crate::routing::read(db, g.input.project)
        .await
        .map_err(storage)?;
    if !limits.permits_automatic_repair(settings.revision)
        || settings
            .profiles
            .as_ref()
            .is_none_or(|p| p.revision != profiles.revision)
        || settings.routing.as_deref() != Some(&routing)
    {
        return Ok(Some(Block::Expired));
    }
    for slot in [Slot::Reviewer, Slot::Worker] {
        let Ok(Some(pin)) = g.agent(slot) else {
            return Ok(Some(Block::Policy));
        };
        if pin.profile.definition.billing != Billing::Subscription {
            return Ok(Some(Block::Policy));
        }
        if pin.profile.definition.budget == 0 {
            return Ok(Some(Block::ProfileBudget));
        }
    }
    if crate::coordination::paused(db).await.map_err(storage)? {
        return Ok(Some(Block::Paused));
    }
    if planning::guard(db, g).await.is_err() {
        return Ok(Some(Block::Stale));
    }
    Ok(None)
}

fn worker_budget(s: &Schedule, g: &Generation) -> Result<bool, Error> {
    let tasks = &g.plan().ok_or(Error::Stale)?.tasks;
    let spent: u64 = s
        .tasks
        .iter()
        .zip(tasks)
        .filter(|(_, t)| execution::writer(t).is_some())
        .map(|(entry, _)| u64::from(entry.attempts) * u64::from(entry.requirements.slots()))
        .sum();
    Ok(spent + u64::from(s.tasks[0].requirements.slots())
        <= u64::from(
            g.agent(Slot::Worker)?
                .ok_or(Error::Stale)?
                .profile
                .definition
                .budget,
        ))
}

impl SqliteJournal {
    // Called after staging the intent under BEGIN IMMEDIATE. The final
    // membership check admits that one effect under the same mutex used to
    // retire the owner. Loss before admission rolls the transaction back.
    // Later retirement fences the next intent. Effects require commit success.
    // The executing process can lose its owner while the lease is reserved,
    // before an orphan scan or durable revocation. Read-only projections
    // from other processes cannot determine this from the database alone.
    pub(super) async fn check_verification_owner(
        &self,
        db: &mut SqliteConnection,
        g: &Generation,
    ) -> Result<(), Error> {
        let run = g.input.run;
        let row: Option<(String, bool)> = sqlx::query_as(
            "SELECT command_id, state='Executing' FROM verification_grants JOIN feature_automation
             USING(run_id) WHERE run_id=? AND NOT EXISTS
             (SELECT 1 FROM review_events WHERE run_id=verification_grants.run_id)",
        )
        .bind(run.to_string())
        .fetch_optional(&mut *db)
        .await
        .map_err(storage)?;
        if let Some((id, executing)) = row {
            let command = RequestId::parse(&id).map_err(storage)?;
            if !executing
                || policy(db, g).await?.is_some()
                || !self
                    .automation_owners
                    .lock()
                    .unwrap()
                    .contains(&(run, command))
            {
                return Err(Error::Stale);
            }
        }
        Ok(())
    }

    pub async fn verification_inbox(
        &self,
        project: Option<ProjectId>,
    ) -> Result<Vec<Recovery>, Error> {
        let runs:Vec<String>=sqlx::query_scalar("SELECT s.run_id FROM current_schedules s
          WHERE (?1 IS NULL OR project_id=?1) AND json_extract(s.status,'$')='Failed'
          AND EXISTS(SELECT 1 FROM functional_repairs r WHERE r.run_id=s.run_id) ORDER BY s.id DESC")
          .bind(project.map(|id|id.to_string())).fetch_all(&self.pool).await.map_err(storage)?;
        let mut rows = Vec::new();
        for run in runs {
            if let Some(view) = self
                .verification(RunId::parse(&run).map_err(storage)?)
                .await?
                && matches!(
                    view.stage,
                    Stage::Failed | Stage::Intervention | Stage::Exhausted
                )
                && view.operation.is_some()
                && view.blocked != Some(Block::Cancelled)
            {
                rows.push(view);
            }
        }
        Ok(rows)
    }

    pub async fn verification(&self, run: RunId) -> Result<Option<Recovery>, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let Some((s, g)) = scheduler::load(&mut tx, run).await.map_err(storage)? else {
            return Ok(None);
        };
        let Some(plan) = g.plan().filter(|p| p.repair.is_some()) else {
            return Ok(None);
        };
        let limits = Limits::read(&mut tx, run).await?;
        let budget = quality::budget(&mut tx, run).await.map_err(storage)?;
        let review = inspection::journal::latest(&mut tx, run).await?;
        let latest = s.tasks.last().ok_or(Error::Stale)?;
        let mut view = Recovery {
            run,
            project: s.project,
            sequence: s.sequence,
            operation: latest.current_operation(),
            task: Some(latest.id.clone()),
            sha: None,
            stage: Stage::Worker,
            checks: vec![],
            can_authorize: false,
            can_retry: false,
            cycles: budget.cycles,
            cycle_limit: limits.cycles,
            attempts: 0,
            attempt_limit: limits.attempts,
            failure: None,
            blocked: None,
            write_scope: execution::writer(&plan.tasks[0])
                .ok_or(Error::Stale)?
                .write
                .clone(),
        };
        let writer = s
            .tasks
            .iter()
            .zip(&plan.tasks)
            .rev()
            .find(|(_, t)| execution::writer(t).is_some())
            .ok_or(Error::Stale)?
            .0;
        let mut work = None;
        if let Some(op) = writer.current_operation() {
            let row: Option<String> = sqlx::query_scalar(
                "SELECT state FROM worker_steps WHERE operation=? ORDER BY revision DESC LIMIT 1",
            )
            .bind(op.to_string())
            .fetch_optional(&mut *tx)
            .await
            .map_err(storage)?;
            if let Some(state) = row {
                let stored: axiom_engine::feature::Run =
                    history::decode(&state).map_err(storage)?;
                work = stored.implementation;
                view.sha = work
                    .as_ref()
                    .and_then(|w| w.candidate.as_ref())
                    .map(|c| c.sha.clone());
            }
        }
        let correction = s.derived.contains_key(&writer.id);
        view.stage = match writer.state {
            TaskState::Queued(_) if correction => Stage::CorrectionPlanned,
            TaskState::Active(_) => match work.as_ref().map(|w| w.stage) {
                Some(Step::Testing | Step::Passed) => Stage::TaskCheck,
                Some(Step::Committing | Step::Committed) => Stage::WorkerComplete,
                _ if correction => Stage::Correcting,
                _ => Stage::Worker,
            },
            TaskState::Succeeded => match latest.state {
                TaskState::Failed => Stage::Failed,
                TaskState::Succeeded => match review
                    .as_ref()
                    .filter(|r| r.candidate().sequence == s.sequence)
                {
                    Some(r) if r.clear() => Stage::Ready,
                    Some(r) if r.pending() => Stage::Review,
                    _ => Stage::Intervention,
                },
                _ => Stage::Integrated,
            },
            TaskState::Queued(_) => Stage::Worker,
            _ => Stage::Intervention,
        };
        let mut historical = None;
        let mut current = None;
        if let Some(op) = view.operation {
            current = crate::integration::current(&mut tx, op)
                .await?
                .map(|(_, record)| record);
        } else if correction && writer.state != TaskState::Succeeded && view.sha.is_none() {
            historical = s
                .tasks
                .iter()
                .rev()
                .find(|t| t.state == TaskState::Superseded)
                .and_then(|t| t.operation);
            if let Some(op) = historical {
                current = crate::integration::current(&mut tx, op)
                    .await?
                    .map(|(_, record)| record);
            }
        }
        if let Some(record) = &current {
            if record.phase == Phase::Checking
                && matches!(latest.state,TaskState::Active(l) if l.unknown)
                && s.state != State::Running
            {
                view.failure = Some(Failure::Uncertain);
            }
            let diagnosis = Diagnosis::read(
                &mut tx,
                &g,
                &s,
                record,
                &budget,
                work.as_ref().and_then(|w| w.candidate.as_ref()),
            )
            .await?;
            view.attempts = diagnosis
                .checks
                .iter()
                .filter(|check| matches!(check.result, ResultKind::Failed(_)))
                .filter_map(|check| check.attempts)
                .max()
                .unwrap_or_default();
            if historical.is_some() {
                view.sha = diagnosis.sha.clone();
            }
            if latest.state == TaskState::Failed {
                diagnosis.explain(&mut tx, &g, &s, &mut view).await?;
            }
            view.checks = diagnosis.checks;
        }
        let expired = needs_grant(&s, &g) && fenced(&mut tx, run).await?;
        if s.state != State::Running || expired {
            view.stage = Stage::Intervention;
            view.can_authorize = false;
            view.can_retry = false;
            view.blocked = Some(if s.state == State::Cancelled {
                Block::Cancelled
            } else if expired {
                Block::Expired
            } else {
                Block::Paused
            });
        }
        tx.commit().await.map_err(storage)?;
        let stale = match (&current, &review) {
            (_, Some(review)) if view.stage == Stage::Ready => {
                !inspection::candidate::matches_recorded(self, review.candidate()).await
            }
            (Some(record), _) if view.can_authorize || view.can_retry => {
                !worker::graph::current(self, &g, record)
                    .await
                    .unwrap_or(false)
            }
            _ => false,
        };
        if stale {
            view.blocked = Some(Block::Stale);
            view.stage = Stage::Intervention;
            view.can_authorize = false;
            view.can_retry = false;
        }
        if self.automation(run).await? == Some(crate::automation::State::Revoked) {
            view.blocked = Some(Block::Revoked);
            view.can_authorize = false;
            view.can_retry = false;
            view.stage = Stage::Intervention;
        }
        Ok(Some(view))
    }
}

impl SqliteJournal {
    /// Check Git and the complete dependency closure without a SQLite lock.
    /// Then compare the same immutable terminal receipt and sequence under
    /// the reservation lock. The caller cannot supply a diagnosis or scope.
    pub async fn correct_verification(
        &self,
        failure: FailedVerification,
        contextual: bool,
    ) -> Result<bool, Error> {
        let FailedVerification {
            run,
            sequence,
            operation,
        } = failure;
        let grant = self.automation.as_ref().ok_or(Error::Stale)?;
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let (s, g) = scheduler::load(&mut tx, run)
            .await
            .map_err(storage)?
            .ok_or(Error::Stale)?;
        let (_, record) = crate::integration::current(&mut tx, operation)
            .await?
            .ok_or(Error::Stale)?;
        tx.commit().await.map_err(storage)?;
        if s.sequence != sequence
            || s.state != State::Running
            || !g.plan().is_some_and(|p| p.repair.is_some())
            || !s
                .tasks
                .last()
                .is_some_and(|t| t.state == TaskState::Failed && t.operation == Some(operation))
            || record.phase != Phase::Failed
            || !worker::graph::current(self, &g, &record).await?
        {
            return Err(Error::Stale);
        }
        let writer = s
            .tasks
            .iter()
            .zip(&g.plan().ok_or(Error::Stale)?.tasks)
            .rev()
            .find(|(_, t)| execution::writer(t).is_some())
            .and_then(|(w, _)| w.current_operation())
            .ok_or(Error::Stale)?;
        let tip = self
            .worker_run(writer)
            .await?
            .and_then(|r| r.implementation?.candidate)
            .ok_or(Error::Stale)?;
        if record.suite.as_ref().and_then(|s| s.vector.values().next()) != Some(&tip.sha) {
            return Err(Error::Stale);
        }
        let options = self.pool.connect_options();
        let profile = options.get_filename().parent().ok_or(Error::Storage)?;
        let root = crate::git::canonical(&profile.join("worktrees")).await?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (current, projected) = scheduler::load(&mut tx, run)
            .await
            .map_err(storage)?
            .ok_or(Error::Stale)?;
        if current != s
            || projected != g
            || inspection::journal::latest(&mut tx, run).await?.is_some()
            || policy(&mut tx, &g).await?.is_some()
            || crate::integration::current(&mut tx, operation)
                .await?
                .is_none_or(|(_, r)| r != record)
            || !worker_budget(&s, &g)?
        {
            return Err(Error::Stale);
        }
        let budget = quality::budget(&mut tx, run).await.map_err(storage)?;
        let evidence = Diagnosis::read(&mut tx, &g, &s, &record, &budget, Some(&tip)).await?;
        if !evidence.failure.is_some_and(Failure::repairable) || evidence.problems.is_empty() {
            return Err(Error::InvalidCandidate);
        }
        if contextual {
            grant
                .bind_verification(&mut tx, &g, Some(operation))
                .await?;
        }
        if !grant.owns_verification(&mut tx, run).await? {
            return Err(Error::Stale);
        }
        let (outcome, _) =
            quality::reserve_repair(&mut tx, run, OperationId::new(), evidence.problems)
                .await
                .map_err(storage)?;
        match outcome {
            RepairOutcome::Granted { .. } => {
                let command = RequestId::new();
                repair::extend(&mut tx, run, sequence, command, Some(&root), |s, g| {
                    Extension::recover(s, g, operation, evidence.objective)
                })
                .await?;
                self.record_input(&mut tx, run).await.map_err(storage)?;
                self.automatic_correction(&mut tx, run, command)
                    .await
                    .map_err(storage)?;
                self.check_verification_owner(&mut tx, &g).await?;
                tx.commit().await.map_err(storage)?;
                Ok(true)
            }
            RepairOutcome::Decision(_) if !contextual => {
                tx.commit().await.map_err(storage)?;
                Ok(false)
            }
            _ => Err(Error::Stale),
        }
    }
}
