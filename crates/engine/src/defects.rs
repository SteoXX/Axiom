//! A report is an assertion to check. Only reproducible evidence can make it
//! actionable. A command, a scan or a model response grants no write access.
use crate::{
    catalog::Repository,
    clarification::ProjectId,
    ids::{DefectId, OperationId, RequestId, RunId},
    implementation::CommitId,
    inspection::Severity,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Stable scenario name shared by equivalent journeys, independent of prose.
    pub scenario: String,
    pub title: String,
    pub description: String,
    pub severity: Severity,
    pub impact: String,
    pub steps: String,
    pub expected: String,
    pub observed: String,
    pub environment: String,
    pub evidence: String,
}

impl Report {
    pub fn valid(&self) -> bool {
        (1..=128).contains(&self.scenario.len())
            && self
                .scenario
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
            && self.severity >= Severity::Low
            && self.title.len() <= 240
            && self.expected.trim() != self.observed.trim()
            && [
                &self.title,
                &self.description,
                &self.steps,
                &self.expected,
                &self.observed,
                &self.impact,
                &self.environment,
            ]
            .iter()
            .all(|s| crate::planning::valid_input(s))
            && self.evidence.len() <= 4096
            && !self.evidence.contains('\0')
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Reported {
        report: Box<Report>,
        failure_line: String,
    },
    Journey,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub project: ProjectId,
    pub repository: Repository,
    pub command: String,
    pub source: Source,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub exit: Option<i32>,
    pub output: String,
    pub duration_ms: u64,
    pub changed: bool,
}

impl Receipt {
    pub fn complete(&self) -> bool {
        !self.changed && complete_output(&self.output)
    }

    pub fn matches_failure(&self, line: &str) -> bool {
        self.exit == Some(1)
            && self.complete()
            && !line.trim().is_empty()
            && self.output.lines().any(|value| value == line)
    }
}

pub(crate) fn complete_output(value: &str) -> bool {
    !value.contains("\n[…]\n") && !value.contains(['\0', '\u{fffd}'])
}

/// The comparison is part of the immutable plan, outside the writer checkout.
/// Accommodate a single platform line terminator, never trim the actual value.
pub(crate) fn output_value(value: &str) -> &str {
    value
        .strip_suffix("\r\n")
        .or_else(|| value.strip_suffix('\n'))
        .unwrap_or(value)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Assertion {
    Output(String),
    FailureLine(String),
    Journey,
}

impl Assertion {
    pub(crate) fn pass_condition(&self) -> String {
        match self {
            Self::Output(_) => {
                "Exits 0 and prints the expected output, ignoring one final line ending.".into()
            }
            Self::FailureLine(line) => format!("Exits 0 without the diagnostic line {line:?}."),
            Self::Journey => "Exits 0 without an AXIOM_JOURNEY marker.".into(),
        }
    }

    /// The matching exit status from the two original reproduction receipts.
    pub(crate) fn reproduction_exit(&self) -> i32 {
        match self {
            Self::Output(_) => 0,
            Self::FailureLine(_) | Self::Journey => 1,
        }
    }

    pub fn accepts(&self, output: &str) -> bool {
        complete_output(output)
            && match self {
                Self::Output(expected) => output_value(output) == output_value(expected),
                Self::FailureLine(line) => !output.lines().any(|value| value == line),
                Self::Journey => !crate::journeys::has_marker(output),
            }
    }
}

/// A worker's claim about a selected defect. Independent checks and review
/// determine whether the candidate met that criterion.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum WorkerDisposition {
    Addressed,
    Unresolved,
    #[default]
    Unverified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Confirmed,
    NeedsEvidence,
    Passed,
    Inconclusive,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub attempt: u8,
    pub checkout: Option<std::path::PathBuf>,
    pub output: Option<std::path::PathBuf>,
    pub owner: Option<RequestId>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    #[serde(default)]
    pub pending: Option<Pending>,
    pub operation: OperationId,
    pub probe: Probe,
    pub base: CommitId,
    pub receipts: Vec<Receipt>,
    pub outcome: Outcome,
    pub report: Option<Report>,
    pub defect: Option<DefectId>,
    pub repair: Option<RunId>,
}

impl Observation {
    pub fn selectable(&self) -> bool {
        self.outcome == Outcome::Confirmed
            && self.defect.is_some()
            && self.pending.is_none()
            && self.repair.is_none()
    }

    pub fn automatic_severity(&self) -> bool {
        self.report
            .as_ref()
            .is_some_and(|r| r.severity >= Severity::Medium)
    }
}

/// A required declaration, even for an apparently small change. Uncertainty
/// requires manual approval. Never infer low impact from a narrow path.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Impact {
    Routine,
    SharedContract,
    ConsequentialData,
    Both,
    Uncertain,
}

/// Explicit consent for one selection on one repository and base. A caller
/// can choose observation IDs but cannot supply a diagnosis or a task graph.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Promotion {
    pub project: ProjectId,
    pub operations: Vec<OperationId>,
    pub write: String,
    pub automatic: bool,
    pub impact: Impact,
}

impl Promotion {
    pub const MAX: usize = 8;
    pub fn valid(&self) -> bool {
        (1..=Self::MAX).contains(&self.operations.len())
            && self
                .operations
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == self.operations.len()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Invalid,
    Stale,
    Unavailable,
    Uncertain,
    Storage,
    Denied,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_assertion_is_distinct_from_runner_failure() {
        let mut result = Receipt {
            exit: Some(1),
            output: "expected 9, got 10\n".into(),
            duration_ms: 2,
            changed: false,
        };
        assert!(result.matches_failure("expected 9, got 10"));
        assert!(!result.matches_failure("got 10"));
        let corrupt = String::from_utf8_lossy(&[0xfe]).to_string();
        result.output = String::from_utf8_lossy(&[0xff]).to_string();
        assert!(!result.matches_failure(&corrupt));
        result.output = "expected 9, got 10\n".into();
        result.changed = true;
        assert!(!result.matches_failure("expected 9, got 10"));
        result.changed = false;
        result.exit = Some(2);
        assert!(!result.matches_failure("expected 9, got 10"));
    }
}

/// A verified label describes the recorded candidate, never the source branch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepairState {
    Approval,
    Historical,
    Reconcile(OperationId),
    Queued,
    Running,
    Reviewing,
    NeedsAction,
    Verified(CommitId),
}
