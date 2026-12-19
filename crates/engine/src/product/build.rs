//! An approved batch becomes one ordinary schedule. Only a verified
//! checkpoint can satisfy dependencies or advance the product checkout.
use super::{Error, Increment, Product, Status};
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
    pub increments: Vec<String>,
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
    pub batch: Vec<String>,
    pub checkpoints: Vec<Checkpoint>,
    pub pending: Option<Checkpoint>,
    pub package: Option<PathBuf>,
    pub settings: Box<EffectiveSettings>,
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
        }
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

    pub fn done(&self, id: &str) -> bool {
        self.checkpoints
            .iter()
            .any(|c| c.increments.iter().any(|i| i == id))
    }

    pub(super) fn invalidate(&mut self, affected: &BTreeSet<String>) {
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
            && saved.revision == current.revision
            && saved.flags == current.flags
            && saved.autonomy == current.autonomy
            && saved.limits == current.limits
    }
}

impl Product {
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
            target: crate::catalog::Target::Local(directory),
            base: "main".into(),
            checks,
        };
        registration.validate().map_err(|_| Error::Invalid)?;
        Ok(registration)
    }

    pub fn instructions(&self) -> Result<String, Error> {
        let registration = self.registration()?;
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
