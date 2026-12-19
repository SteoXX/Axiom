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
    pub fn matches_failure(&self, line: &str) -> bool {
        self.exit == Some(1)
            && !self.changed
            && !line.trim().is_empty()
            && !self.output.contains("\n[…]\n")
            && self.output.lines().any(|value| value == line)
    }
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
        result.changed = true;
        assert!(!result.matches_failure("expected 9, got 10"));
        result.changed = false;
        result.exit = Some(2);
        assert!(!result.matches_failure("expected 9, got 10"));
    }
}
