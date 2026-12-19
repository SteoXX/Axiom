//! Versioned product decisions, independent of any repository. Only an explicit
//! approval authorizes the current roadmap. It never grants a worker launch.
pub mod build;
mod design;
mod roadmap;
use crate::{
    clarification::ProjectId,
    decisions::Question,
    ids::RunId,
    planning::{Model, valid_input},
};
pub use design::*;
pub use roadmap::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Invalid,
    Stale,
    Denied,
    Storage,
    Unavailable,
    Uncertain,
    ReviewTooLarge,
    UnsupportedPatch,
    PatchTooLarge,
    ArchiveTooLarge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Draft,
    Planning,
    Questions,
    Proposed,
    Rejected,
    Approved,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // boxed once at the IPC boundary
pub enum Action {
    Save(Brief),
    Edit(Proposal),
    Reject(String),
    Approve,
    Answer(Vec<String>),
    Generate(Model),
    Inspect,
    Explore {
        style: String,
        image: Option<Vec<u8>>,
    },
    Annotate(usize, String),
    RejectConcept(usize, String),
    Vary(usize),
    Choose(usize),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Suggestion {
    Questions(Vec<Question>),
    Roadmap(Box<Proposal>),
}

impl Suggestion {
    pub fn validate(&self) -> Result<(), Error> {
        match self {
            Self::Roadmap(p) => p.validate(),
            Self::Questions(group) => {
                let mut unique = BTreeSet::new();
                if (1..=8).contains(&group.len())
                    && group.iter().all(|q| {
                        q.valid()
                            && q.recommended.is_some()
                            && unique.insert(q.question.trim().to_lowercase())
                    })
                {
                    Ok(())
                } else {
                    Err(Error::Invalid)
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Product {
    pub project: ProjectId,
    pub sequence: i64,
    pub brief: Brief,
    pub proposal: Option<Proposal>,
    pub status: Status,
    pub planning: Option<RunId>,
    pub questions: Vec<Question>,
    pub answers: Vec<(String, String)>,
    pub approved: BTreeSet<IncrementId>,
    pub rejection: String,
    pub design: Option<Design>,
    #[serde(default)]
    pub build: Option<Box<build::Build>>,
}

impl Product {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            sequence: 0,
            brief: Brief::default(),
            proposal: None,
            status: Status::Draft,
            planning: None,
            questions: Vec::new(),
            answers: Vec::new(),
            approved: BTreeSet::new(),
            rejection: String::new(),
            design: None,
            build: None,
        }
    }

    fn revision(&self) -> Result<Self, Error> {
        let mut next = self.clone();
        next.sequence = next.sequence.checked_add(1).ok_or(Error::Invalid)?;
        Ok(next)
    }

    fn ensure_editable(&self) -> Result<(), Error> {
        if self.build.as_ref().is_some_and(|b| !b.editable()) {
            return Err(Error::Denied);
        }
        if self.planning.is_some() {
            return Err(Error::Uncertain);
        }
        Ok(())
    }

    pub fn apply(&self, action: Action) -> Result<Self, Error> {
        self.ensure_editable()?;
        let mut next = self.revision()?;
        match action {
            Action::Save(brief) => {
                brief.validate()?;
                if Field::ALL
                    .iter()
                    .all(|&f| brief.get(f) == self.brief.get(f))
                    && self.brief.visual == brief.visual
                {
                    return Err(Error::Stale);
                }
                next.invalidate(self.impact(&brief));
                if brief.visual != self.brief.visual {
                    next.design = None;
                }
                next.brief = brief;
                // Older unanswered questions remain inspectable on their original snapshot.
                next.questions.clear();
                next.status = Status::Draft;
            }
            Action::Answer(answers) if self.status == Status::Questions => {
                if answers.len() != self.questions.len() || !answers.iter().all(|a| valid_input(a))
                {
                    return Err(Error::Invalid);
                }
                next.answers
                    .extend(next.questions.drain(..).map(|q| q.question).zip(answers));
                next.status = Status::Draft;
            }
            Action::Edit(proposal) if self.status != Status::Questions => {
                self.brief.validate()?;
                proposal.validate()?;
                next.propose(proposal);
            }
            Action::Reject(reason) if self.status == Status::Proposed => {
                if !valid_input(&reason) {
                    return Err(Error::Invalid);
                }
                next.rejection = reason;
                next.status = Status::Rejected;
            }
            Action::Approve if self.status == Status::Proposed => {
                self.brief.validate()?;
                let proposal = self.proposal.as_ref().ok_or(Error::Invalid)?;
                proposal.validate()?;
                if !proposal.open.trim().is_empty()
                    || !self.uncovered().is_empty()
                    || (self.brief.visual && self.reference().is_none())
                {
                    return Err(Error::Denied);
                }
                self.validate_context(proposal)?;
                next.approved = proposal.increments.iter().map(|i| i.id.clone()).collect();
                next.status = Status::Approved;
            }
            Action::Explore { .. }
            | Action::Annotate(..)
            | Action::RejectConcept(..)
            | Action::Vary(_)
            | Action::Choose(_) => next.design_action(action)?,
            _ => return Err(Error::Denied),
        }
        Ok(next)
    }

    pub fn begin(&self, run: RunId) -> Result<Self, Error> {
        self.ensure_editable()?;
        if self.status == Status::Questions {
            return Err(Error::Denied);
        }
        self.brief.validate()?;
        let mut next = self.revision()?;
        next.planning = Some(run);
        next.status = Status::Planning;
        Ok(next)
    }

    /// None means confirmed failure. Missing acknowledgement leaves the
    /// original intent pending and does not call this transition.
    pub fn finish(&self, run: RunId, response: Option<Suggestion>) -> Result<Self, Error> {
        if self.planning != Some(run) || self.status != Status::Planning {
            return Err(Error::Stale);
        }
        let mut next = self.revision()?;
        if let Some(reply) = &response {
            reply.validate()?;
        }
        next.planning = None;
        match response {
            Some(Suggestion::Questions(group)) => {
                next.questions = group;
                next.status = Status::Questions;
            }
            Some(Suggestion::Roadmap(p)) => next.propose(*p),
            None => next.status = Status::Draft,
        }
        Ok(next)
    }

    fn propose(&mut self, proposal: Proposal) {
        if let Some(old) = &self.proposal {
            let mut changed = old.changes(&proposal);
            if self.design.is_some() && self.concepts(old) != self.concepts(&proposal) {
                changed.extend(old.affected(|i| i.fields.contains(&Field::Style)));
                self.design = None;
            }
            self.invalidate(changed);
        }
        self.proposal = Some(proposal);
        self.rejection.clear();
        self.status = Status::Proposed;
    }

    fn invalidate(&mut self, affected: BTreeSet<IncrementId>) {
        if self.proposal.as_ref().is_some_and(|p| {
            p.increments
                .iter()
                .any(|i| affected.contains(&i.id) && i.fields.contains(&Field::Style))
        }) {
            self.design = None;
        }
        if let Some(b) = &mut self.build {
            b.invalidate(&affected);
        }
        self.approved.retain(|id| !affected.contains(id));
    }

    pub fn next(&self) -> Option<&Increment> {
        if self.status != Status::Approved {
            return None;
        }
        self.proposal.as_ref()?.increments.iter().find(|i| {
            self.approved.contains(&i.id) && self.build.as_ref().is_none_or(|b| !b.done(&i.id))
        })
    }

    pub fn impact(&self, brief: &Brief) -> BTreeSet<IncrementId> {
        let layout_changed = brief.visual != self.brief.visual
            || (self.brief.visual
                && [Field::Idea, Field::Journey, Field::Features]
                    .iter()
                    .any(|&f| brief.get(f) != self.brief.get(f)));
        self.proposal
            .as_ref()
            .map(|p| {
                p.affected(|i| {
                    i.fields.iter().any(|&f| {
                        brief.get(f) != self.brief.get(f) || (f == Field::Style && layout_changed)
                    })
                })
            })
            .unwrap_or_default()
    }

    pub fn uncovered(&self) -> BTreeSet<Field> {
        let mut required: BTreeSet<_> = Field::ALL
            .into_iter()
            .filter(|&f| {
                !self.brief.get(f).trim().is_empty() || (f == Field::Style && self.brief.visual)
            })
            .collect();
        if let Some(p) = &self.proposal {
            for field in p.increments.iter().flat_map(|i| &i.fields) {
                required.remove(field);
            }
        }
        required
    }
}

#[cfg(test)]
mod tests;
