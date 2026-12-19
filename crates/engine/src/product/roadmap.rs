use super::Error;
use crate::{
    implementation::TestCommand,
    planning::{TaskId, area, valid_input},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Field {
    Idea,
    Goals,
    Users,
    Features,
    Journey,
    Functional,
    Quality,
    Platforms,
    Technology,
    Style,
    Assumptions,
    Exclusions,
    Acceptance,
}

impl Field {
    pub const ALL: [Field; 13] = [
        Self::Idea,
        Self::Goals,
        Self::Users,
        Self::Features,
        Self::Journey,
        Self::Functional,
        Self::Quality,
        Self::Platforms,
        Self::Technology,
        Self::Style,
        Self::Assumptions,
        Self::Exclusions,
        Self::Acceptance,
    ];
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub fields: BTreeMap<Field, String>,
    pub visual: bool,
}

impl Brief {
    pub fn get(&self, field: Field) -> &str {
        self.fields
            .get(&field)
            .map(String::as_str)
            .unwrap_or_default()
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if valid_input(self.get(Field::Idea))
            && self.fields.values().all(|v| v.is_empty() || valid_input(v))
        {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

/// Keep the stable roadmap identity through approval, execution and recovery.
/// An editor can hold partial input. Only valid task names can be approved.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IncrementId(String);

impl From<String> for IncrementId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for IncrementId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl std::borrow::Borrow<str> for IncrementId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for IncrementId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl PartialEq<&str> for IncrementId {
    fn eq(&self, value: &&str) -> bool {
        self.0 == *value
    }
}

impl IncrementId {
    pub(crate) fn task(&self) -> Result<TaskId, Error> {
        TaskId::try_from(self.0.clone()).map_err(|_| Error::Invalid)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub specification: String,
    pub architecture: String,
    pub stack: String,
    pub rationale: String,
    pub alternatives: String,
    pub tradeoffs: String,
    pub assumptions: String,
    pub exclusions: String,
    pub testing: String,
    pub completion: String,
    pub risks: String,
    pub open: String,
    pub increments: Vec<Increment>,
    pub run: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Increment {
    pub id: IncrementId,
    pub milestone: String,
    pub title: String,
    pub objective: String,
    pub criteria: Vec<String>,
    pub depends: Vec<IncrementId>,
    pub fields: Vec<Field>,
    pub scope: Vec<String>,
    pub checks: Vec<String>,
}

fn unique<T: Ord>(items: &[T]) -> bool {
    items.len() == items.iter().collect::<BTreeSet<_>>().len()
}

impl Proposal {
    pub fn validate(&self) -> Result<(), Error> {
        if ![
            &self.specification,
            &self.architecture,
            &self.stack,
            &self.rationale,
            &self.alternatives,
            &self.tradeoffs,
            &self.assumptions,
            &self.exclusions,
            &self.testing,
            &self.completion,
            &self.risks,
            &self.run,
        ]
        .iter()
        .all(|v| valid_input(v))
            || (!self.open.is_empty() && !valid_input(&self.open))
            || self.increments.is_empty()
        {
            return Err(Error::Invalid);
        }
        let mut earlier = BTreeSet::new();
        let mut commands = BTreeSet::new();
        for i in &self.increments {
            if i.id.task().is_err()
                || !valid_input(&i.milestone)
                || !valid_input(&i.title)
                || !valid_input(&i.objective)
                || i.criteria.is_empty()
                || !unique(&i.criteria)
                || !i.criteria.iter().all(|c| valid_input(c))
                || i.fields.is_empty()
                || !unique(&i.fields)
                || i.scope.is_empty()
                || !unique(&i.scope)
                || !i.scope.iter().all(|s| area(s))
                || i.checks.is_empty()
                || !unique(&i.checks)
                || i.checks.iter().any(|c| TestCommand::parse(c).is_err())
                || !unique(&i.depends)
                || !i.depends.iter().all(|d| earlier.contains(d))
                || !earlier.insert(&i.id)
            {
                return Err(Error::Invalid);
            }
            commands.extend(&i.checks);
        }
        // All commands must fit one authorized repository registration.
        if commands.len() > 32 {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    /// Dependencies always appear earlier in this order. A single forward
    /// pass therefore closes the changed set over all transitive consumers.
    pub(super) fn affected(&self, changed: impl Fn(&Increment) -> bool) -> BTreeSet<IncrementId> {
        let mut affected = BTreeSet::new();
        for i in &self.increments {
            if changed(i) || i.depends.iter().any(|d| affected.contains(d)) {
                affected.insert(i.id.clone());
            }
        }
        affected
    }

    pub(super) fn changes(&self, next: &Self) -> BTreeSet<IncrementId> {
        let by_id: BTreeMap<_, _> = next.increments.iter().map(|i| (&i.id, i)).collect();
        // Changes to the shared implementation contract span all branches.
        // Changes to commentary alone do not revoke independent approvals.
        let shared = self.stack != next.stack || self.architecture != next.architecture;
        self.affected(|i| {
            shared
                || by_id.get(&i.id) != Some(&i)
                || [
                    (Field::Idea, self.specification != next.specification),
                    (Field::Assumptions, self.assumptions != next.assumptions),
                    (Field::Exclusions, self.exclusions != next.exclusions),
                    (Field::Quality, self.testing != next.testing),
                    (Field::Acceptance, self.completion != next.completion),
                ]
                .into_iter()
                .any(|(field, changed)| changed && i.fields.contains(&field))
        })
    }
}
