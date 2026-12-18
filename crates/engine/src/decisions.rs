//! Operator-selected autonomy for a single run.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Autonomy {
    Assisted,
    Supervised,
    #[default]
    Autonomous,
    FullAutonomous,
}

mod policy;
pub use policy::*;

use crate::{
    clarification::ProjectId,
    ids::{RequestId, RunId},
    implementation::CommitId,
    planning::valid_input,
    planning::{self, Binding, Generation, Journal, PlanId, Revision, State, Task, TaskId},
};
use std::num::NonZeroU64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question: String,
    pub reason: String,
    pub choices: Vec<Choice>,
    /// One-based, like the criterion numbers in a proposal.
    pub recommended: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub label: String,
    pub consequence: String,
    pub preview: Option<Preview>,
}

/// Data-only wireframes. No external resources, markup or scripts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub layout: Layout,
    pub fields: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    Row,
    Stack,
}

impl Question {
    pub fn valid(&self) -> bool {
        if !valid_input(&self.question) || !valid_input(&self.reason) {
            return false;
        }
        if self.choices.is_empty() {
            return self.recommended.is_none();
        }
        let n = self.choices.len();
        if !(2..=6).contains(&n)
            || !self
                .recommended
                .is_some_and(|i| (1..=n).contains(&usize::from(i)))
        {
            return false;
        }
        let visual = self.choices[0].preview.is_some();
        let mut labels = std::collections::BTreeSet::new();
        self.choices.iter().all(|c| {
            valid_input(&c.label)
                && valid_input(&c.consequence)
                && labels.insert(c.label.trim().to_lowercase())
                && c.preview.is_some() == visual
                && c.preview.as_ref().is_none_or(|p| {
                    (1..=6).contains(&p.fields.len())
                        && p.fields.iter().all(|f| f.len() <= 100 && valid_input(f))
                })
        })
    }
}

/// One immutable planning journal entry can ask at most one question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionId {
    pub plan: PlanId,
    pub sequence: NonZeroU64,
}

impl std::fmt::Display for DecisionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.plan, self.sequence)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Owner {
    Planner,
    Task(TaskId),
    T3 {
        project: ProjectId,
        binding: Binding,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub id: DecisionId,
    pub project: ProjectId,
    pub request: RequestId,
    pub run: RunId,
    pub revision: Revision,
    pub candidate: Option<CommitId>,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub context: Context,
    pub brief: String,
    #[serde(default)]
    pub criteria: Vec<String>,
    pub task: Option<Task>,
    /// Only T3 can supply the native question body.
    pub question: Option<Question>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// One-based choice or a standalone free-text answer.
    pub choice: Option<u8>,
    pub text: String,
}

impl Answer {
    pub fn valid(&self, question: &Question) -> bool {
        match self.choice {
            Some(i) => {
                (1..=question.choices.len()).contains(&usize::from(i))
                    && (self.text.is_empty() || valid_input(&self.text))
            }
            None => valid_input(&self.text),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub decision: Decision,
    pub answer: Answer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    /// A mutation may have completed before its reply was lost.
    Unconfirmed,
    Invalid,
    Native,
    Stale,
    AlreadyAnswered,
    PlanChanged,
    CandidateChanged,
    OwnerChanged,
    Replaced,
    Storage,
    Unavailable,
}

impl Error {
    pub fn expired(self) -> bool {
        matches!(
            self,
            Self::Stale
                | Self::AlreadyAnswered
                | Self::PlanChanged
                | Self::CandidateChanged
                | Self::OwnerChanged
                | Self::Replaced
        )
    }
}

impl Context {
    pub fn current(&self, generation: &Generation) -> Result<Decision, Error> {
        if self.project != generation.input.project
            || self.request != generation.input.request
            || self.run != generation.input.run
        {
            return Err(Error::Stale);
        }
        if self.id.plan != generation.id || self.revision != generation.revision {
            return Err(Error::PlanChanged);
        }
        if let State::Clarified(resolution) = &generation.state
            && resolution.decision.context == *self
        {
            return Err(Error::AlreadyAnswered);
        }
        let decision = generation.decision()?.ok_or(Error::Replaced)?;
        if self.owner != decision.context.owner {
            return Err(Error::OwnerChanged);
        }
        if self.candidate != decision.context.candidate {
            return Err(Error::CandidateChanged);
        }
        if self.id != decision.context.id {
            return Err(Error::Replaced);
        }
        Ok(decision)
    }
}

impl From<planning::Error> for Error {
    fn from(error: planning::Error) -> Self {
        match error {
            planning::Error::Stale => Self::Stale,
            planning::Error::Storage => Self::Storage,
            planning::Error::Invalid(_) => Self::Invalid,
            planning::Error::Limit | planning::Error::Provider(_) => Self::Unavailable,
        }
    }
}

impl Generation {
    pub fn decision(&self) -> Result<Option<Decision>, Error> {
        let mut candidate = None;
        let mut task = None;
        let mut owner = Owner::Planner;
        let question = match &self.state {
            State::NeedsInput { question, reason } => Some(Question {
                question: question.clone(),
                reason: reason.clone(),
                choices: vec![],
                recommended: None,
            }),
            State::Options(q) => Some(q.clone()),
            State::TaskQuestion {
                affected,
                head,
                prompt,
            } => {
                if affected.project != self.input.project {
                    return Err(Error::Invalid);
                }
                owner = Owner::Task(affected.id.clone());
                candidate = head.clone();
                task = Some((**affected).clone());
                Some(prompt.clone())
            }
            State::NativePending => {
                owner = Owner::T3 {
                    project: self.t3_project,
                    binding: self.binding.clone().ok_or(Error::Invalid)?,
                };
                None
            }
            _ => return Ok(None),
        };
        if question.as_ref().is_some_and(|q| !q.valid()) {
            return Err(Error::Invalid);
        }
        let sequence = u64::try_from(self.sequence)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or(Error::Invalid)?;
        Ok(Some(Decision {
            context: Context {
                id: DecisionId {
                    plan: self.id,
                    sequence,
                },
                project: self.input.project,
                request: self.input.request,
                run: self.input.run,
                revision: self.revision,
                candidate,
                owner,
            },
            brief: self.input.brief.clone(),
            criteria: self.input.criteria.clone(),
            task,
            question,
        }))
    }

    /// The caller must append the returned transition using the original sequence.
    pub fn ask_task(
        &self,
        id: &TaskId,
        head: Option<CommitId>,
        prompt: Question,
    ) -> Result<Self, Error> {
        let State::NonExecutable { tasks, .. } = &self.state else {
            return Err(Error::Stale);
        };
        let affected = tasks.iter().find(|t| t.id == *id).ok_or(Error::Stale)?;
        if !prompt.valid() || affected.project != self.input.project {
            return Err(Error::Invalid);
        }
        let mut next = self.clone();
        next.sequence = next.sequence.checked_add(1).ok_or(Error::Stale)?;
        next.state = State::TaskQuestion {
            affected: Box::new(affected.clone()),
            head,
            prompt,
        };
        Ok(next)
    }
}

/// The journal's atomic sequence check also covers races after this read.
/// The answer is local input, never a permission, approval or native message.
pub async fn answer(
    journal: &impl Journal,
    expected: &Context,
    answer: Answer,
) -> Result<Resolution, Error> {
    let mut generation = journal
        .generation(expected.run)
        .await?
        .ok_or(Error::Stale)?;
    let decision = expected.current(&generation)?;
    let question = decision.question.as_ref().ok_or(Error::Native)?;
    if !answer.valid(question) {
        return Err(Error::Invalid);
    }
    let resolution = Resolution { decision, answer };
    generation.sequence = generation.sequence.checked_add(1).ok_or(Error::Stale)?;
    generation.state = State::Clarified(Box::new(resolution.clone()));
    match journal.append(&generation).await {
        Err(planning::Error::Stale) => {
            let latest = journal
                .generation(expected.run)
                .await?
                .ok_or(Error::Stale)?;
            expected.current(&latest)?;
            return Err(Error::Replaced);
        }
        other => other?,
    }
    Ok(resolution)
}
