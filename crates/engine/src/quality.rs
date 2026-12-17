//! One repair cycle covers the entire batch of changes to a reviewed run.
//! Agent, task ownership and the changing candidate revision are deliberately
//! absent from the keys. Only verified resolution ends a problem's streak.
use crate::{
    clarification::ProjectId,
    ids::{OperationId, RunId},
    planning::TaskId,
    settings::Limit,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A stable key assigned by the review boundary, distinct from worker IDs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ProblemId(String);

impl TryFrom<String> for ProblemId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
            return Err("invalid problem identity");
        }
        Ok(Self(value))
    }
}

impl ProblemId {
    pub fn parse(value: &str) -> Result<Self, crate::history::Error> {
        value
            .to_owned()
            .try_into()
            .map_err(|_| crate::history::Error::Stale)
    }
}

impl std::fmt::Display for ProblemId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetDecision {
    pub project: ProjectId,
    pub project_name: Option<String>,
    pub stop: Exhaustion,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairBudget {
    pub cycles: u16,
    pub attempts: BTreeMap<ProblemId, u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exhaustion {
    pub id: OperationId,
    pub run: RunId,
    pub limit: Limit,
    pub maximum: u16,
    pub used: u16,
    pub problems: BTreeSet<ProblemId>,
    /// A scheduler retry counts task attempts, separate from reviewed repairs.
    pub task: Option<TaskId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    Stop,
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairOutcome {
    Granted { cycle: u16 },
    AlreadyGranted { cycle: u16 },
    Decision(Exhaustion),
}

impl RepairBudget {
    /// Check the entire batch before charging any of its members. A failed
    /// check produces one decision even if several limits apply.
    pub fn reserve(
        &mut self,
        run: RunId,
        problems: &BTreeSet<ProblemId>,
        cycles: u16,
        attempts: u16,
    ) -> RepairOutcome {
        let spent = |key: &ProblemId| self.attempts.get(key).copied().unwrap_or_default();
        let exhausted = problems
            .iter()
            .filter(|key| spent(key) >= attempts)
            .collect::<Vec<_>>();
        let decision = if self.cycles >= cycles {
            Some((Limit::RepairCycles, cycles, self.cycles, problems.clone()))
        } else {
            exhausted.iter().map(|key| spent(key)).max().map(|used| {
                (
                    Limit::Attempts,
                    attempts,
                    used,
                    exhausted.into_iter().cloned().collect(),
                )
            })
        };
        if let Some((limit, maximum, used, problems)) = decision {
            return RepairOutcome::Decision(Exhaustion {
                id: OperationId::new(),
                run,
                limit,
                maximum,
                used,
                problems,
                task: None,
            });
        }
        self.cycles += 1;
        for key in problems {
            *self.attempts.entry(key.clone()).or_default() += 1;
        }
        RepairOutcome::Granted { cycle: self.cycles }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_identity_rejects_empty_or_ambiguous_values() {
        for invalid in ["", " ", "data ", "data\ncontract"] {
            assert!(ProblemId::parse(invalid).is_err());
        }
    }

    #[test]
    fn one_cost_per_batch_and_no_partial_charge_or_implicit_resolution() {
        let mut budget = RepairBudget::default();
        let run = RunId::new();
        let batch = [
            ProblemId::parse("api").unwrap(),
            ProblemId::parse("data").unwrap(),
        ]
        .into();
        assert_eq!(
            budget.reserve(run, &batch, 4, 2),
            RepairOutcome::Granted { cycle: 1 }
        );
        budget.reserve(run, &[ProblemId::parse("api").unwrap()].into(), 4, 2);
        budget.reserve(run, &[ProblemId::parse("other").unwrap()].into(), 4, 2);
        let before = budget.clone();
        let RepairOutcome::Decision(stop) = budget.reserve(run, &batch, 4, 2) else {
            panic!()
        };
        assert_eq!(stop.problems, [ProblemId::parse("api").unwrap()].into());
        assert_eq!(budget, before);
    }

    #[test]
    fn zero_means_no_automatic_work() {
        for (cycles, attempts, limit) in [(0, 2, Limit::RepairCycles), (3, 0, Limit::Attempts)] {
            let mut budget = RepairBudget::default();
            let RepairOutcome::Decision(stop) = budget.reserve(
                RunId::new(),
                &[ProblemId::parse("api").unwrap()].into(),
                cycles,
                attempts,
            ) else {
                panic!()
            };
            assert_eq!(stop.limit, limit);
            assert_eq!(budget, RepairBudget::default());
        }
    }
}
