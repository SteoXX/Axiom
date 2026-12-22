//! Inputs and evidence for the local integration of scheduled tasks.
use crate::{
    catalog::{Repository, Target},
    clarification::Profile,
    feature::{Binding, Error, Phase, Run},
    ids::RepositoryId,
    implementation::{Candidate, CommitId, Evidence},
    planning::{Check, TaskId},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{collections::BTreeMap, num::NonZeroU16};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub repository: Repository,
    pub base: CommitId,
}
impl Pin {
    pub fn path(&self) -> Result<&Path, Error> {
        match &self.repository.registration.target {
            Target::Local(path) => Ok(path),
            Target::T3(_) => Err(Error::Destination),
        }
    }

    /// The caller records this intent before Git.create. The checkout base may
    /// be the integrated dependency tip instead of the registered source base.
    pub fn writer(&self, root: &Path, base: CommitId) -> Result<Run, Error> {
        let id = Uuid::new_v4();
        Ok(Run {
            id,
            profile: Profile::LocalCodex,
            revision: 1,
            repository: self.path()?.into(),
            base: base.to_string(),
            branch: format!("axiom/{id}"),
            path: root.join(id.to_string()),
            phase: Phase::Preparing,
            cancelled: false,
            project: None,
            binding: None,
            prompt_bytes: None,
            implementation: None,
            delivery: None,
        })
    }
}

/// One completed contribution. Bind it to the scheduler's launch, known
/// session, approved base and immutable worker commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contribution {
    pub task: TaskId,
    pub repository: RepositoryId,
    pub run: Run,
    pub session: Binding,
    pub candidate: Candidate,
}
pub type Vector = BTreeMap<RepositoryId, CommitId>;
pub type Pins = BTreeMap<RepositoryId, Pin>;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Conflict {
        repository: RepositoryId,
        left: CommitId,
        right: CommitId,
    },
    Invalid(Error),
}
impl From<Error> for Failure {
    fn from(value: Error) -> Self {
        Self::Invalid(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resources {
    pub output: PathBuf,
    pub port: Option<NonZeroU16>,
}
impl Resources {
    /// A fixed port, if any, must come from the scheduler’s exclusive resources.
    pub fn for_run(run: &Run, port: Option<NonZeroU16>) -> Self {
        Self {
            output: run.path.with_file_name(format!("{}-output", run.id)),
            port,
        }
    }
}

/// Identity of the original feature checkout, distinct from its scheduler grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FeatureRunId(Uuid);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    // Schema 12 stored the feature UUID under this key.
    #[serde(rename = "operation")]
    pub feature_run: FeatureRunId,
    pub session: Binding,
    pub candidate: CommitId,
}
pub type Sources = BTreeMap<RepositoryId, BTreeMap<TaskId, Source>>;
pub fn sources(items: &[Contribution]) -> Result<Sources, Error> {
    let mut result = Sources::new();
    for item in items {
        let value = Source {
            feature_run: FeatureRunId(item.run.id),
            // Optional usage can arrive later. It is not dependency evidence.
            session: Binding {
                measurement: None,
                ..item.session.clone()
            },
            candidate: item.candidate.sha.clone(),
        };
        if result
            .entry(item.repository)
            .or_default()
            .insert(item.task.clone(), value)
            .is_some()
        {
            return Err(Error::InvalidInput);
        }
    }
    Ok(result)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suite {
    pub vector: Vector,
    pub copies: BTreeMap<RepositoryId, Run>,
    pub resources: Resources,
    pub sources: Sources,
    pub pins: Pins,
    pub commands: Vec<Check>,
    pub evidence: Vec<Evidence>,
    /// Independent assertion outcomes, including zero-exit mismatches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verdicts: Vec<bool>,
    pub stale: bool,
}
impl Suite {
    pub fn accepted(&self, index: usize, plan: &crate::planning::review::Plan) -> bool {
        let Some((check, e)) = self.commands.get(index).zip(self.evidence.get(index)) else {
            return false;
        };
        self.copies
            .get(&check.repository)
            .is_some_and(|run| e.passed_in(run))
            && crate::verification::classify(e, plan.assertions.get(&check.command), None, false)
                == crate::verification::ResultKind::Passed
    }

    pub fn passed(&self) -> bool {
        !self.stale
            && !self.commands.is_empty()
            && (self.verdicts.is_empty()
                || (self.verdicts.len() == self.commands.len() && self.verdicts.iter().all(|v| *v)))
            && self.commands.len() == self.evidence.len()
            && self.commands.iter().zip(&self.evidence).all(|(check, e)| {
                self.copies
                    .get(&check.repository)
                    .is_some_and(|run| e.passed_in(run))
            })
    }
    pub fn prepare(
        root: &Path,
        pins: &Pins,
        vector: Vector,
        items: &[Contribution],
        commands: Vec<Check>,
        port: Option<NonZeroU16>,
    ) -> Result<Self, Error> {
        if pins.is_empty()
            || pins.keys().ne(vector.keys())
            || items
                .iter()
                .any(|item| !pins.contains_key(&item.repository))
            || commands.iter().any(|check| {
                !pins
                    .get(&check.repository)
                    .is_some_and(|pin| pin.repository.registration.checks.contains(&check.command))
            })
        {
            return Err(Error::InvalidInput);
        }
        let copies: BTreeMap<_, _> = pins
            .iter()
            .map(|(id, pin)| Ok((*id, pin.writer(root, vector[id].clone())?)))
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            resources: Resources::for_run(copies.values().next().ok_or(Error::InvalidInput)?, port),
            pins: pins.clone(),
            sources: sources(items)?,
            commands,
            vector,
            copies,
            evidence: vec![],
            verdicts: vec![],
            stale: false,
        })
    }
}
