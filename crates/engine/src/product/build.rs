//! An approved batch becomes one ordinary schedule. Only a verified
//! checkpoint can satisfy dependencies or advance the product checkout.
use super::{Error, Increment, IncrementId, Product, Proposal, Status};
use crate::{
    catalog::Registration,
    ids::{OperationId, RepositoryId, RunId},
    implementation::CommitId,
    settings::EffectiveSettings,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Action {
    Start { directory: PathBuf, automatic: bool },
    Pause,
    Resume { automatic: bool },
    Inspect,
    AbandonInitialization,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    Initializing,
    Ready,
    Working,
    Reviewing,
    Checkpointing,
    Packaging,
    Complete,
    Paused,
    Blocked,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub increments: Vec<IncrementId>,
    pub run: RunId,
    pub head: CommitId,
    pub checks: Vec<String>,
    pub sequence: i64,
    pub review: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub directory: PathBuf,
    pub operation: OperationId,
    pub automatic: bool,
    pub phase: Phase,
    pub fault: Option<Error>,
    pub repository: Option<RepositoryId>,
    pub base: Option<CommitId>,
    pub active: Option<RunId>,
    pub batch: Vec<IncrementId>,
    pub checkpoints: Vec<Checkpoint>,
    pub pending: Option<Checkpoint>,
    pub package: Option<PathBuf>,
    pub settings: Box<EffectiveSettings>,
    // Older pending receipts must reproduce their original AGENTS.md bytes.
    #[serde(default)]
    current_run_instructions: bool,
}

impl Build {
    pub fn new(directory: PathBuf, automatic: bool, settings: EffectiveSettings) -> Self {
        Self {
            directory,
            automatic,
            phase: Phase::Initializing,
            fault: None,
            operation: OperationId::new(),
            repository: None,
            base: None,
            active: None,
            batch: vec![],
            checkpoints: vec![],
            pending: None,
            package: None,
            settings: Box::new(settings),
            current_run_instructions: true,
        }
    }

    pub fn can_pause(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Working | Phase::Reviewing)
    }

    pub fn can_resume(&self) -> bool {
        matches!(self.phase, Phase::Ready | Phase::Paused | Phase::Blocked)
    }

    pub fn editable(&self) -> bool {
        self.active.is_none()
            && self.base.is_some()
            && self.pending.is_none()
            && matches!(
                self.phase,
                Phase::Paused | Phase::Complete | Phase::Blocked | Phase::Ready
            )
    }

    pub fn done(&self, id: &IncrementId) -> bool {
        self.checkpoints
            .iter()
            .any(|c| c.increments.iter().any(|i| i == id))
    }

    pub(super) fn invalidate(&mut self, affected: &BTreeSet<IncrementId>) {
        // Preserve the actual head even if its evidence became historical.
        // Revised work must start from the user's latest verified tree.
        for c in &mut self.checkpoints {
            c.increments.retain(|id| !affected.contains(id));
        }
        self.checkpoints.retain(|c| !c.increments.is_empty());
        self.phase = Phase::Paused;
        self.automatic = false;
        self.package = None;
    }

    pub fn accepts(&self, current: &EffectiveSettings) -> bool {
        let saved = &self.settings;
        saved.profiles == current.profiles
            && saved.routing == current.routing
            && saved.flags == current.flags
            && saved.autonomy == current.autonomy
            && saved.limits == current.limits
    }
}

impl Product {
    /// Release only the unconfirmed initialization intent. Prior snapshots
    /// retain the original operation and directory for manual inspection.
    pub fn release_initialization(&self) -> Result<Self, Error> {
        let b = self.execution()?;
        if b.phase != Phase::Initializing
            || b.base.is_some()
            || b.repository.is_some()
            || b.active.is_some()
            || b.pending.is_some()
            || !b.checkpoints.is_empty()
            || !b.batch.is_empty()
            || b.package.is_some()
        {
            return Err(Error::Denied);
        }
        let mut next = self.revision()?;
        next.build = None;
        Ok(next)
    }

    /// Call only after observing the original owner marker and exact Git head.
    pub fn acknowledge(&self, advance: bool) -> Result<Self, Error> {
        let b = self.execution()?;
        let receipt = b.pending.clone().ok_or(Error::Uncertain)?;
        if b.phase != Phase::Checkpointing
            || b.active != Some(receipt.run)
            || b.batch.is_empty()
            || receipt.increments != b.batch
            || b.base.is_none()
            || b.batch
                .iter()
                .any(|id| b.done(id) || !self.approved.contains(id))
        {
            return Err(Error::Stale);
        }
        let mut next = self.transition(|b| {
            b.base = Some(receipt.head.clone());
            b.checkpoints.push(receipt);
            b.pending = None;
            b.active = None;
            b.batch.clear();
            b.fault = None;
            b.phase = Phase::Ready;
        })?;
        if !advance
            || next.next().is_some()
                && (!b.automatic
                    || b.settings.autonomy.value == crate::decisions::Autonomy::Assisted)
        {
            next.build.as_mut().ok_or(Error::Stale)?.phase = Phase::Paused;
        }
        Ok(next)
    }

    pub(crate) fn conventions(&self, proposal: &Proposal) -> String {
        format!(
            "Implement only the current increment. Preserve earlier behavior and AGENTS.md. Axiom packages tracked files. {}\n{}\n{}",
            proposal.architecture,
            proposal.stack,
            self.reference().unwrap_or_default()
        )
    }

    pub(crate) fn objective(&self, increment: &Increment) -> String {
        let mut text = increment.objective.clone();
        for field in &increment.fields {
            let value = self.brief.get(*field);
            if !value.is_empty() {
                text.push_str(&format!("\n{field:?}: {value}"));
            }
        }
        text
    }

    // Reject oversized fixed content while it is still editable. Scheduling
    // also checks the fully composed prompt with the current agent profile.
    pub(super) fn validate_context(&self, proposal: &Proposal) -> Result<(), Error> {
        let fixed = self.conventions(proposal).len();
        for item in &proposal.increments {
            if fixed + self.objective(item).len() + item.title.len() + item.checks.join(", ").len()
                > crate::clarification::MAX_INPUT
                || !crate::planning::valid_input(&item.criteria.join("\n"))
            {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }

    pub fn ready_to_package(&self) -> bool {
        self.status == Status::Approved
            && self.next().is_none()
            && self.build.as_deref().is_some_and(|b| {
                b.can_resume()
                    && b.active.is_none()
                    && b.pending.is_none()
                    && b.base.is_some()
                    && !b.checkpoints.is_empty()
            })
    }

    pub fn execution(&self) -> Result<&Build, Error> {
        self.build.as_deref().ok_or(Error::Stale)
    }

    pub fn transition(&self, update: impl FnOnce(&mut Build)) -> Result<Self, Error> {
        let mut next = self.revision()?;
        update(next.build.as_deref_mut().ok_or(Error::Stale)?);
        Ok(next)
    }

    pub fn start_build(&self, build: Build) -> Result<Self, Error> {
        if self.build.is_some()
            || self.next().is_none()
            || self.status != Status::Approved
            || self.brief.visual && self.reference().is_none()
        {
            return Err(Error::Denied);
        }
        let mut next = self.revision()?;
        next.build = Some(Box::new(build));
        Ok(next)
    }

    pub fn registration(&self) -> Result<Registration, Error> {
        let directory = self.execution()?.directory.clone();
        let checks = self
            .proposal
            .as_ref()
            .ok_or(Error::Invalid)?
            .increments
            .iter()
            .flat_map(|i| i.checks.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let registration = Registration {
            profile: None,
            target: crate::catalog::Target::Local(directory),
            base: "main".into(),
            checks,
        };
        registration.validate().map_err(|_| Error::Invalid)?;
        Ok(registration)
    }

    pub fn instructions(&self) -> Result<String, Error> {
        let registration = self.registration()?;
        if self.execution()?.current_run_instructions {
            return Ok("# Product workspace\n\nWork only on the assigned increment and approved paths. Keep the product runnable offline where specified. Include updated tests and launch instructions. Follow the registered checks supplied with the current run. Axiom owns Git operations, checks, review and packaging. Do not commit, publish, delegate or edit this file.\n".into());
        }
        Ok(format!(
            "# Product workspace\n\nWork only on the assigned increment and approved paths. Keep the product runnable offline where specified. Include updated tests and launch instructions. Axiom owns Git operations, checks, review and packaging. Do not commit, publish, delegate or edit this file.\n\n## Registered checks\n\n{}\n",
            registration
                .checks
                .iter()
                .map(|s| format!("- `{s}`"))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    }

    /// Keep a milestone barrier. Only mutually independent, disjoint
    /// increments can share writer leases and a final integrated check.
    pub fn batch(&self) -> Result<Vec<&Increment>, Error> {
        let first = self.next().ok_or(Error::Denied)?;
        let build = self.execution()?;
        let mut writers = vec![];
        let mut paths = Vec::<String>::new();
        for i in &self.proposal.as_ref().ok_or(Error::Invalid)?.increments {
            if build.done(&i.id) {
                continue;
            }
            if i.milestone != first.milestone || writers.len() == 63 {
                break;
            }
            if !self.approved.contains(&i.id) || !i.depends.iter().all(|d| build.done(d)) {
                continue;
            }
            let current: Vec<_> = i.scope.iter().map(|s| s.to_lowercase()).collect();
            if current.iter().any(|s| {
                paths
                    .iter()
                    .any(|p| crate::planning::contains(s, p) || crate::planning::contains(p, s))
            }) {
                continue;
            }
            writers.push(i);
            paths.extend(current);
        }
        if writers.first() != Some(&first) {
            return Err(Error::Denied);
        }
        Ok(writers)
    }
}
