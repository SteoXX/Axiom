//! Model proposals are untrusted. Validating a plan never authorizes a worker.
mod generation;
mod prompt;
pub use prompt::{MAX_PLAN_BYTES, MAX_STANDARD_BYTES};
pub mod review;
mod validate;
pub use crate::ids::PlanId;
pub use generation::*;
pub use validate::Invalid;
pub(crate) use validate::{area, collides, contains};

use crate::{
    clarification::ProjectId,
    ids::{RepositoryId, RequestId, RunId},
    linked::Target,
};
use serde::{Deserialize, Serialize};
use std::num::{NonZeroU16, NonZeroU64};

pub(crate) fn valid_input(value: &str) -> bool {
    crate::clarification::valid_input(value) && !value.contains('\0')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision(pub NonZeroU64);

impl Revision {
    pub const FIRST: Self = Self(NonZeroU64::MIN);
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct TaskId(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTaskId;

impl std::fmt::Display for InvalidTaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("expected 1 to 64 ASCII letters, digits, hyphens or underscores")
    }
}

impl std::error::Error for InvalidTaskId {}

impl TryFrom<String> for TaskId {
    type Error = InvalidTaskId;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (1..=64).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            Ok(Self(value))
        } else {
            Err(InvalidTaskId)
        }
    }
}

impl std::fmt::Display for TaskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Frozen request and the caller's repository permissions. Conventions are
/// descriptive only and never grant access to more files or commands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub project: ProjectId,
    pub request: RequestId,
    pub run: RunId,
    pub brief: String,
    pub criteria: Vec<String>,
    pub repositories: Vec<Repository>,
    pub single_task: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub id: RepositoryId,
    pub project: ProjectId,
    pub target: Target,
    pub conventions: String,
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub capabilities: Vec<Capability>,
    pub commands: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Capability {
    Read,
    Write,
    Check,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Developer,
    Integrator,
    Verifier,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub repository: RepositoryId,
    pub read: Vec<String>,
    pub write: Vec<String>,
}

/// The containing task is responsible for this check. Criteria are numbered
/// from one in the original, immutable request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub criterion: NonZeroU16,
    pub repository: RepositoryId,
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub id: TaskId,
    pub title: String,
    pub objective: String,
    pub dependencies: Vec<TaskId>,
    pub project: ProjectId,
    pub target: Target,
    pub scopes: Vec<Scope>,
    pub role: Role,
    pub capabilities: Vec<Capability>,
    pub outputs: Vec<String>,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Proposal {
    Options(crate::decisions::Question),
    Clarify {
        question: String,
        reason: String,
    },
    Plan {
        rationale: String,
        tasks: Vec<Task>,
    },
    Assessed {
        rationale: String,
        tasks: Vec<Task>,
        impacts: std::collections::BTreeSet<review::Impact>,
    },
}
