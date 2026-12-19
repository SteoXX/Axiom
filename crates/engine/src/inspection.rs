//! An independent reviewer supplies evidence. The engine owns identity,
//! severity policy, assignment, and the decision to request a repair.
mod assess;
mod context;
mod prompt;
#[cfg(test)]
mod tests;

use crate::{
    clarification::{self, ProjectId},
    feature::{Error, LaunchError},
    ids::{OperationId, RepositoryId, RunId},
    implementation::CommitId,
    parallel::Vector,
    planning::{self, Binding, Check, Input, TaskId, review::Plan},
    quality::ProblemId,
    scheduler::Provider,
};
pub use assess::decide_finding;

pub use context::{Context, Coverage, File, MAX_REVIEW_INPUT};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Candidate {
    pub run: RunId,
    pub sequence: i64,
    pub input: Input,
    pub plan: Plan,
    pub vector: Vector,
    pub operations: BTreeMap<TaskId, OperationId>,
    /// Every writer tip, including a reverted tree with an empty patch.
    pub changes: BTreeMap<RepositoryId, Change>,
    pub checks: Vec<CheckResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Change {
    pub base: CommitId,
    pub diff: String,
    pub owners: BTreeMap<String, TaskId>,
    pub commits: Vec<CommitId>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckResult {
    pub owner: TaskId,
    pub check: Check,
    pub vector: Vector,
    pub exit: i32,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Packet {
    pub candidate: Candidate,
    pub prior: Vec<Finding>,
    /// Previous cumulative patches, retained for local verification only.
    #[serde(default)]
    pub prior_changes: BTreeMap<RepositoryId, Change>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Job {
    /// Absent only for the original single-packet protocol.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Box<crate::profiles::Pin>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<Box<crate::routing::Decision>>,
    pub id: OperationId,
    pub project: ProjectId,
    pub packet: Packet,
}

impl Job {
    pub fn title(&self) -> String {
        format!("Axiom review {}", self.id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ReviewResult {
    Running,
    Failed,
    Completed(Report),
}

pub trait ReviewThreads {
    /// A fixed route requested at launch and checked on every successful
    /// inspection. Adapters without that guarantee supply no route evidence.
    fn review_route(&self, _job: &Job) -> Option<clarification::Profile> {
        None
    }

    fn preflight(&self, job: &Job) -> impl Future<Output = Result<Provider, clarification::Error>>;
    fn launch(
        &self,
        job: &Job,
        provider: &Provider,
    ) -> impl Future<Output = Result<Binding, LaunchError>>;
    fn inspect(
        &self,
        job: &Job,
        binding: Option<&Binding>,
    ) -> impl Future<Output = Result<(Binding, ReviewResult), clarification::Error>>;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<Coverage>,
    pub vector: Vector,
    pub criteria: Vec<Decision>,
    pub findings: Vec<Observation>,
    pub resolutions: Vec<Resolution>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub criterion: u16,
    pub met: bool,
    /// Exact successful command for this one-based criterion.
    pub evidence: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    pub key: ProblemId,
    /// One exact repair citation per resolved blocker, separated by newlines.
    /// A reverted file instead requires one matching verification command.
    pub evidence: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Cosmetic,
    Suggestion,
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Behavior,
    Contract,
    Data,
    Permissions,
    Concurrency,
    Performance,
    Accessibility,
    Tests,
    Style,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub severity: Severity,
    pub description: String,
    pub impact: String,
    pub evidence: String,
    pub repository: RepositoryId,
    pub path: String,
    pub criterion: Option<u16>,
    pub kind: Kind,
    pub disputed: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Disposition {
    Confirmed,
    Disputed,
    Informational,
    Resolved,
    Dismissed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Finding {
    pub key: ProblemId,
    /// Distinct blocking citations in a merged repair unit. For a singleton
    /// or an older packet, conservatively use all lines of blocking evidence.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub blocking_evidence: BTreeSet<String>,
    pub severity: Severity,
    pub description: String,
    pub impact: String,
    pub evidence: String,
    pub repository: RepositoryId,
    pub path: String,
    pub owner: TaskId,
    pub sha: CommitId,
    pub criterion: Option<u16>,
    pub kind: Kind,
    pub unmet: bool,
    pub disposition: Disposition,
}

impl Finding {
    pub fn blocking(&self) -> bool {
        self.disposition != Disposition::Resolved
            && (self.unmet
                || (self.severity >= Severity::Medium
                    && self.disposition != Disposition::Dismissed))
    }

    fn cosmetic_note(&self) -> bool {
        self.disposition == Disposition::Informational && self.severity == Severity::Cosmetic
    }

    pub fn actionable(&self, cosmetics: bool) -> bool {
        (self.blocking() && self.disposition == Disposition::Confirmed)
            || (cosmetics && self.cosmetic_note() && !self.unmet)
    }
}
