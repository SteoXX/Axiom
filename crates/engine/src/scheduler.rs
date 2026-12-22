//! Admission for the approved, local planning graph. A lease is a reservation
//! for the entire controlled worker tree, including while its fate is unknown.
mod extension;
pub use crate::ids::OperationId;
use crate::{
    clarification::ProjectId,
    decisions::{Action, Outcome, Policy},
    history::Status,
    ids::{RepositoryId, RunId},
    planning::{self, Capability, Generation, Scope, Task, TaskId, review::Disposition},
};
pub use extension::{Extension, RepairEvidence};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Trusted adapter data, separate from the model's task proposal.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirements {
    pub resources: BTreeSet<String>,
    pub delegation: Delegation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delegation {
    #[default]
    None,
    Managed {
        descendants: u16,
        depth: u16,
    },
    Opaque,
}

impl Requirements {
    pub fn slots(&self) -> u32 {
        match self.delegation {
            Delegation::Managed { descendants, .. } => 1 + u32::from(descendants),
            _ => 1,
        }
    }

    /// Only canonical keys can name the same exclusive port. A command
    /// receives at most one explicitly reserved listening port.
    pub fn port(&self) -> Result<Option<std::num::NonZeroU16>, Error> {
        let mut port = None;
        for value in self
            .resources
            .iter()
            .filter_map(|s| s.strip_prefix("port:"))
        {
            let number: std::num::NonZeroU16 = value.parse().map_err(|_| Error::Invalid)?;
            if number.to_string() != value || port.replace(number).is_some() {
                return Err(Error::Invalid);
            }
        }
        Ok(port)
    }

    fn valid(&self) -> bool {
        self.port().is_ok()
            && self
                .resources
                .iter()
                .all(|r| !r.is_empty() && r.trim() == r && !r.chars().any(char::is_control))
            && !matches!(self.delegation, Delegation::Managed { descendants, depth }
            if depth == 0 || depth > descendants)
    }
}

/// Opaque identity of the qualified provider process. Only a fresh start
/// needs it. Inspection always follows the durable thread and turn instead.
#[derive(Clone, PartialEq, Eq)]
pub struct PoolIdentity(pub String);

impl std::fmt::Debug for PoolIdentity {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("PoolIdentity(..)")
    }
}

/// One local T3 pool. Capacity includes existing Axiom turns, not free slots.
/// A provider that cannot bound delegation must leave controlled false.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Provider {
    pub capacity: u16,
    #[serde(skip)]
    pub instance: Option<PoolIdentity>,
    pub capabilities: BTreeSet<Capability>,
    pub permitted: bool,
    pub paid_usage_allowed_or_unused: bool,
    pub controlled: bool,
}

impl Provider {
    /// Capacity and capabilities of the qualified local route. Constructing
    /// this description does not grant permission to invoke a provider.
    pub fn local(capacity: u16) -> Self {
        use Capability::*;
        Self {
            capacity,
            instance: None,
            capabilities: [Read, Write, Check].into(),
            permitted: true,
            paid_usage_allowed_or_unused: true,
            controlled: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Error {
    Paused,
    /// A mutation may have completed before its reply was lost.
    Unconfirmed,
    Offline,
    Profile,
    Worker,
    Storage,
    Stale,
    Unapproved,
    Invalid,
    Confirmation,
    RepairTooLarge,
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blocked {
    Paused,
    Unavailable,
    Priority,
    Dependency,
    Permission,
    InvalidScope,
    PaidUsage,
    Capability,
    Opaque,
    Depth,
    Attempts,
    Usage,
    Files,
    Resource,
    Project,
    Global,
    Provider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Running,
    Paused,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    Pause,
    Resume,
    Cancel,
    Retry(TaskId),
}

/// Only submit terminal observations after checking the original operation
/// and confirming that its entire worker tree has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Succeeded,
    Failed,
    Unknown,
    Running,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub operation: OperationId,
    pub slots: u32,
    pub cancel_requested: bool,
    pub unknown: bool,
    pub provider_capacity: u16,
    /// Recomputed for the view. Never trust a saved assessment of the plan.
    #[serde(skip)]
    pub invalid_scope: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeStatus {
    Verified,
    Legacy,
    Invalid,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    scopes: ScopeStatus,
    pub generation: Generation,
    pub routing: Option<Box<crate::routing::Decision>>,
    pub task: Task,
    pub lease: Lease,
    pub requirements: Requirements,
    // This is deliberately absent from the durable lease. Reopening or
    // inspecting an operation cannot reconstitute the original start grant.
    start: Option<OperationId>,
    instance: Option<PoolIdentity>,
}

impl Launch {
    pub fn worker_profile(
        &self,
    ) -> Result<Option<crate::clarification::Profile>, crate::clarification::Error> {
        use crate::{clarification::Error, profiles::Slot};
        if let Some(preview) = self.generation.routing(
            Slot::Worker,
            self.routing.as_ref().is_some_and(|d| d.request.repair),
        )? {
            let decision = self.routing.as_deref().ok_or(Error::Denied)?;
            let preview = if decision.request.scoring == crate::routing::Scoring::Legacy
                && !self.may_start()
            {
                let mut legacy = preview;
                legacy.request.scoring = crate::routing::Scoring::Legacy;
                legacy.replay()
            } else {
                preview.for_task(&self.task)
            };
            if decision.chosen != preview.chosen
                || !decision.admitted_by(&preview)
                || decision.request.target != self.task.target
                || u32::from(decision.request.slots) != self.lease.slots
            {
                return Err(Error::Denied);
            }
            return decision.profile().map(Some);
        }
        self.generation
            .agent(Slot::Worker)?
            .map(|pin| pin.route().map_err(|_| Error::Denied))
            .transpose()
    }

    /// Only call on reconstructed leases, after the decision lookup.
    pub fn evidence_valid(&self) -> bool {
        self.scopes_valid()
            && (crate::execution::writer(&self.task).is_none()
                || self
                    .generation
                    .workspace
                    .as_ref()
                    .is_none_or(|w| w.settings.routing.is_none())
                || self.routing.is_some())
    }

    pub fn scopes_valid(&self) -> bool {
        self.scopes != ScopeStatus::Invalid
    }

    pub fn reserved_repositories(&self) -> Vec<RepositoryId> {
        if self.scopes == ScopeStatus::Verified {
            self.task.scopes.iter().map(|s| s.repository).collect()
        } else {
            self.generation
                .input
                .repositories
                .iter()
                .map(|r| r.id)
                .collect()
        }
    }

    fn conflict(&self, req: &Requirements, task: &Task) -> Option<Blocked> {
        // A missing or damaged snapshot cannot establish disjointness.
        if self.scopes != ScopeStatus::Verified && self.generation.input.project == task.project {
            return Some(Blocked::Files);
        }
        conflict(req, task, &self.requirements, &self.task)
    }

    pub fn instance(&self) -> Option<&PoolIdentity> {
        self.instance.as_ref()
    }

    pub fn may_start(&self) -> bool {
        self.start == Some(self.lease.operation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    /// The reason is a projection from current inputs, never a saved grant.
    Queued(Option<Blocked>),
    Active(Lease),
    Succeeded,
    Failed,
    /// Failed read-only leaf retained as evidence, never as a dependency.
    Superseded,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: TaskId,
    pub requirements: Requirements,
    pub attempts: u16,
    pub operation: Option<OperationId>,
    pub state: TaskState,
}

impl ScheduledTask {
    /// A retry retains the previous operation for accounting, but has no
    /// evidence of its own until the scheduler issues the next grant.
    pub fn current_operation(&self) -> Option<OperationId> {
        match self.state {
            TaskState::Queued(_) => None,
            _ => self.operation,
        }
    }

    /// An initial launch is free of the retry gate, even under a zero budget.
    pub fn retry_exhausted(&self, maximum: u16) -> bool {
        self.attempts != 0 && self.attempts >= maximum
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub run: RunId,
    pub sequence: i64,
    pub plan_sequence: i64,
    pub project: ProjectId,
    pub state: State,
    pub tasks: Vec<ScheduledTask>,
    /// Unstarted tasks withdrawn from a partially authorized repair batch.
    /// Their original IDs remain in the append-only extension journal.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    retired: BTreeSet<TaskId>,
    /// Execution-only additions point to their original approved task.
    /// Rebuild from the append-only extensions when reopening a schedule.
    #[serde(skip)]
    pub derived: BTreeMap<TaskId, TaskId>,
    /// Read only from the enqueue event, never from a later projection.
    #[serde(skip)]
    pub approved_scopes: Option<BTreeMap<TaskId, Vec<Scope>>>,
}

/// Read under the same lock as the intent. The counters include all earlier
/// workflows. Lower live limits restrict future grants only.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub global: i64,
    pub project: i64,
    /// Subset of existing turns that have a confirmed running receipt.
    /// Used for projection only. These still consume capacity until terminal.
    pub running_turns: i64,
    pub running_project_turns: i64,
    pub global_limit: u16,
    pub provider_limit: u16,
    pub project_limit: u16,
    pub attempts: u16,
    pub depth: u16,
}

impl Budget {
    pub fn check(&self, slots: u32, provider: u16) -> Result<(), Blocked> {
        let added = i64::from(slots);
        if self.project + added > i64::from(self.project_limit) {
            Err(Blocked::Project)
        } else if self.global + added > i64::from(self.global_limit) {
            Err(Blocked::Global)
        } else if self.global + added > i64::from(provider.min(self.provider_limit)) {
            Err(Blocked::Provider)
        } else {
            Ok(())
        }
    }
}

pub struct Admission<'a> {
    pub provider: &'a Provider,
    pub budget: Budget,
    pub current_grants: bool,
    pub held: &'a [Launch],
}

fn conflict(
    left: &Requirements,
    task: &Task,
    right: &Requirements,
    other: &Task,
) -> Option<Blocked> {
    if !left.resources.is_disjoint(&right.resources) {
        return Some(Blocked::Resource);
    }
    task.scopes
        .iter()
        .any(|x| {
            other
                .scopes
                .iter()
                .any(|y| planning::collides(x, y) || planning::collides(y, x))
        })
        .then_some(Blocked::Files)
}

/// One read of the ready queue. The journal supplies the project rotation
/// order and the run's own durable rank. Serving another run of that project
/// must not erase the first run's place in line for a shared resource.
pub struct Pending {
    pub schedule: Schedule,
    pub generation: Generation,
    rank: (i64, i64),
    drain: Vec<bool>,
    budget: Budget,
}

impl Pending {
    pub fn new(
        mut schedule: Schedule,
        generation: Generation,
        rank: (i64, i64),
        a: &Admission<'_>,
    ) -> Result<Self, Error> {
        schedule.project_queue(&generation, a)?;
        let drain = schedule
            .tasks
            .iter()
            .zip(&generation.plan().ok_or(Error::Storage)?.tasks)
            .map(|(t, task)| {
                matches!(
                    t.state,
                    TaskState::Queued(
                        None | Some(
                            Blocked::Global
                                | Blocked::Project
                                | Blocked::Provider
                                | Blocked::Resource
                                | Blocked::Files
                        )
                    )
                ) && a.can_drain(&t.requirements, task)
            })
            .collect();
        Ok(Self {
            schedule,
            generation,
            rank,
            drain,
            budget: Budget {
                provider_limit: a.budget.provider_limit.min(a.provider.capacity),
                ..a.budget
            },
        })
    }

    pub fn block_usage(&mut self, denied: &BTreeSet<TaskId>) {
        for (t, drains) in self.schedule.tasks.iter_mut().zip(&mut self.drain) {
            if matches!(
                t.state,
                TaskState::Queued(
                    None | Some(
                        Blocked::Global
                            | Blocked::Project
                            | Blocked::Provider
                            | Blocked::Resource
                            | Blocked::Files
                    )
                )
            ) && denied.contains(&t.id)
            {
                t.state = TaskState::Queued(Some(Blocked::Usage));
                *drains = false;
            }
        }
    }

    /// Enforce aging for contended files and named resources independently
    /// of project rotation. This is a projection only. No slot is held.
    pub fn prioritize(queue: &mut [Self]) -> Result<(), Error> {
        let mut order: Vec<_> = queue.iter_mut().collect();
        order.sort_by_key(|row| row.rank);
        let mut older = vec![];
        for row in order {
            let tasks = &row.generation.plan().ok_or(Error::Storage)?.tasks;
            for (i, t) in row.schedule.tasks.iter_mut().enumerate() {
                if !row.drain[i] {
                    continue;
                }
                let task = &tasks[i];
                if older
                    .iter()
                    .any(|&(req, other)| conflict(&t.requirements, task, req, other).is_some())
                {
                    t.state = TaskState::Queued(Some(Blocked::Priority));
                    row.drain[i] = false;
                } else {
                    older.push((&t.requirements, task));
                }
            }
        }
        // A narrower budget may need several releases. Do not replenish
        // the exhausted budget while its oldest eligible contender waits.
        let mut global = false;
        let mut projects = Vec::new();
        for row in queue {
            let owner = row.schedule.project;
            for (i, t) in row.schedule.tasks.iter_mut().enumerate() {
                if global || projects.contains(&owner) {
                    if t.state == TaskState::Queued(None) {
                        t.state = TaskState::Queued(Some(Blocked::Priority));
                    }
                } else if row.drain[i] {
                    match t.state {
                        TaskState::Queued(Some(Blocked::Project)) => {
                            projects.push(owner);
                        }
                        TaskState::Queued(Some(Blocked::Global | Blocked::Provider)) => {
                            global = true
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Reuse the full queue projection, including the ordering of resource
    /// waiters. An ineligible task cannot veto a standalone start.
    pub fn displaced_by_start(&self, owner: Option<ProjectId>) -> bool {
        let same_project = owner == Some(self.schedule.project);
        self.schedule
            .tasks
            .iter()
            .zip(&self.drain)
            .any(|(t, &drains)| {
                if !drains
                    || !matches!(
                        t.state,
                        TaskState::Queued(
                            None | Some(Blocked::Global | Blocked::Project | Blocked::Provider)
                        )
                    )
                {
                    return false;
                }
                let slots = i64::from(t.requirements.slots());
                let total = self.budget.global_limit.min(self.budget.provider_limit);
                self.budget.global + 1 + slots > i64::from(total)
                    || (same_project
                        && self.budget.project + 1 + slots > i64::from(self.budget.project_limit))
            })
    }

    pub fn attempt_limit(&self) -> u16 {
        self.budget.attempts
    }

    pub fn grant(&mut self, provider: &Provider) -> Result<Option<Launch>, Error> {
        self.schedule.grant(&self.generation, provider)
    }
}

impl Admission<'_> {
    /// Only known running workers can be expected to drain. Never stall a
    /// compatible project for a group which needs an unresolved lease to end.
    fn can_drain(&self, req: &Requirements, task: &Task) -> bool {
        let mut available = self.budget;
        available.global -= self.budget.running_turns;
        available.project -= self.budget.running_project_turns;
        for held in self.held {
            if held.lease.unknown || !held.evidence_valid() {
                if held.conflict(req, task).is_some() {
                    return false;
                }
                continue;
            }
            available.global -= i64::from(held.lease.slots);
            if held.task.project == task.project {
                available.project -= i64::from(held.lease.slots);
            }
        }
        available.check(req.slots(), self.provider.capacity).is_ok()
    }
}

impl Schedule {
    pub fn new(
        g: &Generation,
        mut requirements: BTreeMap<TaskId, Requirements>,
        stage_confirmed: bool,
    ) -> Result<Self, Error> {
        let workspace = g.workspace.as_ref().ok_or(Error::Unapproved)?;
        let plan = g.plan().ok_or(Error::Unapproved)?;
        if g.state != planning::State::Review
            || !matches!(
                plan.disposition,
                Disposition::Approved | Disposition::Automatic
            )
            || plan
                .tasks
                .iter()
                .any(|t| !plan.endorsements.contains_key(&t.id))
        {
            return Err(Error::Unapproved);
        }
        plan.validate(&g.input).map_err(|_| Error::Invalid)?;
        crate::execution::check_worker_inputs(g).map_err(|_| Error::Invalid)?;
        let policy = Policy {
            settings: &workspace.settings,
            permitted: true,
            paid_usage_allowed_or_unused: true,
            within_limits: true,
            material_ambiguity: false,
        };
        if policy.evaluate(Action::MajorStage) == Outcome::Confirm && !stage_confirmed {
            return Err(Error::Confirmation);
        }
        let tasks: Vec<_> = plan
            .tasks
            .iter()
            .map(|t| ScheduledTask {
                id: t.id.clone(),
                requirements: requirements.remove(&t.id).unwrap_or_default(),
                attempts: 0,
                operation: None,
                state: TaskState::Queued(None),
            })
            .collect();
        if !requirements.is_empty() || tasks.iter().any(|t| !t.requirements.valid()) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            run: g.input.run,
            sequence: 1,
            plan_sequence: g.sequence,
            project: g.input.project,
            state: State::Running,
            retired: BTreeSet::new(),
            derived: BTreeMap::new(),
            approved_scopes: Some(
                plan.tasks
                    .iter()
                    .map(|t| (t.id.clone(), t.scopes.clone()))
                    .collect(),
            ),
            tasks,
        })
    }

    /// The last active lease may finish while assignment is paused. The
    /// immutable receipt needs explicit consent before starting review.
    pub fn finished_while_paused(&self) -> bool {
        self.state == State::Paused && self.status() == Status::Finished
    }

    pub fn status(&self) -> Status {
        if self
            .tasks
            .iter()
            .any(|t| matches!(t.state, TaskState::Active(_)))
        {
            Status::Active
        } else if self
            .tasks
            .iter()
            .all(|t| matches!(t.state, TaskState::Succeeded | TaskState::Superseded))
        {
            Status::Finished
        } else if self
            .tasks
            .iter()
            .any(|t| matches!(t.state, TaskState::Failed | TaskState::Cancelled))
        {
            Status::Failed
        } else {
            Status::Waiting
        }
    }

    /// A retry can lose its budget while it is queued. Retire that request
    /// under the policy or reservation lock so a later relaxation cannot start it.
    pub fn retire_exhausted_retry(&mut self, attempts: u16) -> Result<Option<OperationId>, Error> {
        let Some(task) = self
            .tasks
            .iter_mut()
            .find(|t| matches!(t.state, TaskState::Queued(_)) && t.retry_exhausted(attempts))
        else {
            return Ok(None);
        };
        let operation = task.operation.ok_or(Error::Storage)?;
        task.state = TaskState::Failed;
        self.advance()?;
        Ok(Some(operation))
    }

    fn advance(&mut self) -> Result<(), Error> {
        self.sequence = self.sequence.checked_add(1).ok_or(Error::Stale)?;
        Ok(())
    }

    /// Before any review, a checks-only extension consists solely of
    /// terminal read-only verifiers. A retry never changes a writer or a
    /// predecessor of an approved correction. The journal fences reviews.
    pub fn standalone_check(&self, id: &TaskId) -> bool {
        self.derived.contains_key(id)
            && self.approved_scopes.as_ref().is_some_and(|approved| {
                self.derived.keys().all(|task| {
                    approved.get(task).is_some_and(|scopes| {
                        !scopes.is_empty() && scopes.iter().all(|s| s.write.is_empty())
                    })
                })
            })
    }

    /// A retry of the terminal read-only verifier cannot replace a writer
    /// or invalidate a descendant. The journal must also prove transience.
    pub fn retry_preserves_dependencies(&self, id: &TaskId) -> bool {
        self.derived.is_empty()
            || self.standalone_check(id)
            || (self.tasks.last().is_some_and(|t| &t.id == id)
                && self.tasks.iter().any(|t| t.state == TaskState::Superseded)
                && self.derived.contains_key(id)
                && self
                    .approved_scopes
                    .as_ref()
                    .and_then(|a| a.get(id))
                    .is_some_and(|scopes| {
                        !scopes.is_empty() && scopes.iter().all(|scope| scope.write.is_empty())
                    }))
    }

    /// Reconcile a settled product cancellation without spending or refunding
    /// attempts. Only a separate retry can run an interrupted writer again.
    pub fn hold_cancelled_product(&mut self) -> Result<(), Error> {
        if self.state != State::Cancelled
            || self
                .tasks
                .iter()
                .any(|t| matches!(t.state, TaskState::Active(_)))
        {
            return Err(Error::Stale);
        }
        for task in &mut self.tasks {
            if task.state == TaskState::Cancelled {
                task.state = if task.attempts == 0 && task.operation.is_none() {
                    TaskState::Queued(None)
                } else {
                    TaskState::Failed
                };
            }
        }
        self.state = State::Paused;
        self.advance()
    }

    pub fn control(&mut self, command: Control, budget: Budget) -> Result<(), Error> {
        if self.state == State::Cancelled || self.status() == Status::Finished {
            return Err(Error::Stale);
        }
        match command {
            Control::Pause if self.state == State::Running => self.state = State::Paused,
            Control::Resume if self.state == State::Paused => self.state = State::Running,
            Control::Cancel => {
                self.state = State::Cancelled;
                for t in &mut self.tasks {
                    match &mut t.state {
                        TaskState::Active(lease) => lease.cancel_requested = true,
                        TaskState::Queued(_) => t.state = TaskState::Cancelled,
                        _ => {}
                    }
                }
            }
            // The complete predecessor set is frozen when review appends
            // work. Replacing any operation would invalidate that reservation.
            Control::Retry(ref id) if !self.retry_preserves_dependencies(id) => {
                return Err(Error::Limit);
            }
            Control::Retry(id) => {
                let t = self
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id && t.state == TaskState::Failed)
                    .ok_or(Error::Stale)?;
                if t.attempts == 0 || t.retry_exhausted(budget.attempts) {
                    return Err(Error::Limit);
                }
                t.state = TaskState::Queued(None);
            }
            _ => return Err(Error::Stale),
        }
        self.advance()
    }

    pub fn observe(
        &mut self,
        operation: OperationId,
        observation: Observation,
    ) -> Result<(), Error> {
        let t = self
            .tasks
            .iter_mut()
            .find(|t| t.operation == Some(operation))
            .ok_or(Error::Stale)?;
        let TaskState::Active(mut lease) = t.state else {
            return Err(Error::Stale);
        };
        if lease.operation != operation {
            return Err(Error::Stale);
        }
        t.state = match observation {
            Observation::Running | Observation::Unknown => {
                lease.unknown = observation == Observation::Unknown;
                TaskState::Active(lease)
            }
            Observation::Succeeded => TaskState::Succeeded,
            Observation::Failed => TaskState::Failed,
            Observation::Cancelled => TaskState::Cancelled,
        };
        self.advance()
    }

    /// Verification of an earlier attempt cannot invalidate a later retry.
    pub fn invalidate_worker(&mut self, operation: OperationId) -> Result<(), Error> {
        let task = self
            .tasks
            .iter_mut()
            .find(|t| t.operation == Some(operation) && t.state == TaskState::Succeeded)
            .ok_or(Error::Stale)?;
        task.state = TaskState::Failed;
        self.advance()
    }

    fn scope_status(&self, g: &Generation, task: &Task) -> ScopeStatus {
        if task.project != self.project
            || task.target != crate::linked::Target::Local
            || task.scopes.is_empty()
        {
            return ScopeStatus::Invalid;
        }
        match &self.approved_scopes {
            Some(original) if original.get(&task.id) == Some(&task.scopes) => ScopeStatus::Verified,
            Some(_) => ScopeStatus::Invalid,
            None if self.derived.is_empty()
                && g.plan().is_some_and(|p| p.validate(&g.input).is_ok()) =>
            {
                ScopeStatus::Legacy
            }
            None => ScopeStatus::Invalid,
        }
    }

    fn blocked(
        &self,
        g: &Generation,
        t: &ScheduledTask,
        task: &Task,
        a: &Admission<'_>,
        spent: u64,
    ) -> Option<Blocked> {
        use Blocked::*;
        if self.state != State::Running {
            return Some(Paused);
        }
        // Legacy leases may reconcile, but a new grant needs the exact
        // approved scopes even when the provider is currently offline.
        if self.scope_status(g, task) != ScopeStatus::Verified {
            return Some(InvalidScope);
        }
        if task.dependencies.iter().any(|d| {
            !self
                .tasks
                .iter()
                .any(|p| p.id == *d && p.state == TaskState::Succeeded)
        }) {
            return Some(Dependency);
        }
        if !a.provider.controlled && a.provider.capacity == 0 {
            return Some(Unavailable);
        }
        if !a.current_grants || !a.provider.permitted {
            return Some(Permission);
        }
        if !a.provider.paid_usage_allowed_or_unused {
            return Some(PaidUsage);
        }
        if !task
            .capabilities
            .iter()
            .all(|c| a.provider.capabilities.contains(c))
        {
            return Some(Capability);
        }
        if !a.provider.controlled || t.requirements.delegation == Delegation::Opaque {
            return Some(Opaque);
        }
        if matches!(t.requirements.delegation, Delegation::Managed{depth,..} if depth > a.budget.depth)
        {
            return Some(Depth);
        }
        if let Some(scope) = crate::execution::writer(task) {
            use crate::profiles::{Error as ProfileError, Grant, Slot};
            let pin = match g.agent(Slot::Worker) {
                Err(_) => return Some(Permission),
                Ok(pin) => pin,
            };
            if let Some(pin) = pin {
                if let Delegation::Managed { descendants, depth } = t.requirements.delegation {
                    match Grant::reserve_tree(
                        pin,
                        &scope.write,
                        a.budget.depth,
                        spent,
                        descendants,
                        depth,
                    ) {
                        Err(ProfileError::Depth) => return Some(Depth),
                        Err(ProfileError::Budget) => return Some(Attempts),
                        Err(_) => return Some(Permission),
                        Ok(()) => {}
                    }
                } else if spent >= u64::from(pin.profile.definition.budget) {
                    return Some(Attempts);
                }
            }
        }
        if t.retry_exhausted(a.budget.attempts) {
            return Some(Attempts);
        }
        for other in a.held {
            if let Some(reason) = other.conflict(&t.requirements, task) {
                return Some(reason);
            }
        }
        a.budget
            .check(t.requirements.slots(), a.provider.capacity)
            .err()
    }

    pub fn project_queue(
        &mut self,
        g: &Generation,
        admission: &Admission<'_>,
    ) -> Result<(), Error> {
        let tasks = &g.plan().ok_or(Error::Storage)?.tasks;
        if self.run != g.input.run
            || self.plan_sequence != g.sequence
            || self.project != g.input.project
            || self.tasks.len() != tasks.len()
        {
            return Err(Error::Storage);
        }
        // Each writer reservation spends the pinned slot budget, including
        // corrections and retries. Pure local checks consume no model turns.
        let spent = self
            .tasks
            .iter()
            .zip(tasks)
            .filter(|(_, task)| crate::execution::writer(task).is_some())
            .map(|(entry, _)| u64::from(entry.attempts) * u64::from(entry.requirements.slots()))
            .sum();
        for (i, task) in tasks.iter().enumerate() {
            let t = &self.tasks[i];
            if task.id != t.id {
                return Err(Error::Storage);
            }
            if matches!(t.state, TaskState::Queued(_)) {
                self.tasks[i].state = TaskState::Queued(self.blocked(g, t, task, admission, spent));
            } else if let TaskState::Active(mut lease) = t.state {
                lease.invalid_scope = self.scope_status(g, task) == ScopeStatus::Invalid;
                self.tasks[i].state = TaskState::Active(lease);
            }
        }
        Ok(())
    }

    /// An idle driver only needs to poll for work that could start when
    /// existing reservations, including other workflows, are released.
    pub fn waiting_for_capacity(&self, admission: &Admission<'_>) -> bool {
        use Blocked::*;
        let budget = admission.budget;
        let cap = budget
            .project_limit
            .min(budget.global_limit)
            .min(admission.provider.capacity);
        self.tasks.iter().any(|t| {
            t.requirements.slots() <= u32::from(cap)
                && matches!(
                    t.state,
                    TaskState::Queued(None | Some(Files | Resource | Project | Global | Provider))
                )
        })
    }

    pub fn launch(&self, g: &Generation, t: &ScheduledTask, lease: Lease) -> Result<Launch, Error> {
        let task = g
            .plan()
            .and_then(|p| p.tasks.iter().find(|item| item.id == t.id))
            .ok_or(Error::Storage)?;
        Ok(Launch {
            scopes: self.scope_status(g, task),
            routing: None,
            generation: g.clone(),
            task: task.clone(),
            lease,
            start: None,
            instance: None,
            requirements: t.requirements.clone(),
        })
    }

    fn grant(&mut self, g: &Generation, provider: &Provider) -> Result<Option<Launch>, Error> {
        if let Some(i) = self
            .tasks
            .iter()
            .position(|t| t.state == TaskState::Queued(None))
        {
            let t = &mut self.tasks[i];
            let lease = Lease {
                operation: OperationId::new(),
                slots: t.requirements.slots(),
                cancel_requested: false,
                unknown: true,
                provider_capacity: provider.capacity,
                invalid_scope: false,
            };
            t.state = TaskState::Active(lease);
            t.operation = Some(lease.operation);
            t.attempts = t.attempts.checked_add(1).ok_or(Error::Limit)?;
            for other in &mut self.tasks {
                if matches!(other.state, TaskState::Queued(_)) {
                    other.state = TaskState::Queued(None);
                }
            }
            self.advance()?;
            let mut launch = self.launch(g, &self.tasks[i], lease)?;
            launch.start = Some(lease.operation);
            launch.instance = provider.instance.clone();
            return Ok(Some(launch));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod resource_tests {
    use super::*;
    #[test]
    fn port_reservations_cannot_alias_or_ambiguously_select_a_listener() {
        let mut r = Requirements::default();
        for bad in ["port:00080", "port:0", "port:+80", "port:65536", "port:"] {
            r.resources = [bad.into()].into();
            assert!(!r.valid());
        }
        r.resources = ["port:8101".into(), "db:test".into()].into();
        assert_eq!(r.port().unwrap().unwrap().get(), 8101);
        r.resources.insert("port:8102".into());
        assert!(!r.valid());
    }
}
