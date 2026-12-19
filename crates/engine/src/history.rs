//! A project-scoped index into the authoritative workflow journals.
use crate::{
    ids::{RequestId, RunId},
    implementation::CommitId,
    settings::{EffectiveSettings, Invalid},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Workflow {
    Clarification,
    Implementation,
    Planning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Active,
    Waiting,
    Finished,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    pub workflow: Option<Workflow>,
    pub status: Option<Status>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub workflow: Workflow,
    /// Absent for the reference-only clarification and isolation journals.
    pub brief: Option<String>,
    pub criteria: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub head: CommitId,
    pub command: String,
    pub exit_code: Option<i32>,
    pub passed: bool,
    pub draft: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub request: Request,
    pub run: RunId,
    pub created: String,
    pub revision: i64,
    pub status: Status,
    pub settings: Option<EffectiveSettings>,
    pub evidence: Option<Evidence>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    pub filter: Filter,
    pub entries: Vec<Entry>,
}

impl History {
    pub fn visible(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| {
            self.filter.workflow.is_none_or(|w| w == e.request.workflow)
                && self.filter.status.is_none_or(|s| s == e.status)
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    /// A mutation may have completed before its reply was lost.
    Unconfirmed,
    Invalid(Invalid),
    Missing,
    Stale,
    Storage,
    NewerSchema,
}

use crate::{
    clarification::{self, ProjectId},
    feature,
    implementation::Stage,
    planning,
};
use std::path::PathBuf;

/// Only an explicit local T3 binding, canonical source or planning project
/// can establish ownership when the original intent is recorded.
pub enum Origin {
    LocalT3(ProjectId),
    Source(PathBuf),
    Project(ProjectId),
}

pub struct Event {
    pub pin_profiles: bool,
    pub request: Request,
    pub run: RunId,
    pub revision: i64,
    pub origin: Origin,
    pub status: Status,
    pub evidence: Option<Evidence>,
}

impl Event {
    pub fn clarification(run: &clarification::Run) -> Result<Self, Error> {
        use clarification::Phase::*;
        Ok(Self {
            pin_profiles: false,
            request: Request {
                id: run.id.try_into().map_err(|_| Error::Storage)?,
                workflow: Workflow::Clarification,
                brief: None,
                criteria: Vec::new(),
            },
            run: run.id.try_into().map_err(|_| Error::Storage)?,
            revision: run.revision,
            origin: Origin::LocalT3(run.project),
            status: match run.phase {
                Waiting => Status::Waiting,
                Completed => Status::Finished,
                phase if phase.terminal() => Status::Failed,
                _ => Status::Active,
            },
            evidence: None,
        })
    }

    pub fn feature(run: &feature::Run) -> Result<Self, Error> {
        let task = run.implementation.as_ref();
        let evidence = task.and_then(|task| {
            let candidate = task.candidate.as_ref()?;
            Some(Evidence {
                head: candidate.sha.clone(),
                command: task.request.command.clone(),
                exit_code: task.evidence.as_ref().and_then(|check| check.exit),
                passed: run.verified_head().is_some(),
                draft: run.delivery.as_ref().and_then(|d| d.url()),
            })
        });
        let status = if !run.permits_replacement() {
            Status::Active
        } else if !run.completed()
            || task.is_some_and(|t| matches!(t.stage, Stage::Failed | Stage::Stale))
        {
            Status::Failed
        } else if task.is_some_and(|t| matches!(t.stage, Stage::Worker | Stage::Committed)) {
            Status::Waiting
        } else {
            Status::Finished
        };
        Ok(Self {
            pin_profiles: false,
            request: Request {
                id: run.id.try_into().map_err(|_| Error::Storage)?,
                workflow: Workflow::Implementation,
                brief: task.map(|t| t.request.brief.clone()),
                criteria: task
                    .map(|t| vec![t.request.criteria.clone()])
                    .unwrap_or_default(),
            },
            run: run.id.try_into().map_err(|_| Error::Storage)?,
            revision: run.revision,
            origin: Origin::Source(run.repository.clone()),
            status,
            evidence,
        })
    }

    pub fn planning(plan: &planning::Generation) -> Self {
        use planning::State::*;
        Self {
            pin_profiles: plan.workspace.is_some(),
            request: Request {
                id: plan.input.request,
                workflow: Workflow::Planning,
                brief: Some(plan.input.brief.clone()),
                criteria: plan.input.criteria.clone(),
            },
            run: plan.input.run,
            revision: plan.sequence,
            origin: Origin::Project(plan.input.project),
            status: match plan.state {
                Launching | Running => Status::Active,
                NativePending
                | NeedsInput { .. }
                | Options(_)
                | TaskQuestion { .. }
                | Clarified(_) => Status::Waiting,
                Review
                    if plan.plan().is_some_and(|p| {
                        p.disposition == planning::review::Disposition::Awaiting
                    }) =>
                {
                    Status::Waiting
                }
                Product(_) | Review | NonExecutable { .. } => Status::Finished,
                _ => Status::Failed,
            },
            evidence: None,
        }
    }
}
