//! Publication of a reviewed graph. A decision authorizes at most one effect.
//! The caller journals it before dispatch and reconciles it before deciding again.
mod record;

pub use record::{Publication, Release, State};

use super::Target;
use crate::{
    decisions::{Action, Gates, Outcome, Policy, Review},
    feature::Error,
    ids::{RepositoryId, RunId},
    implementation::CommitId,
    inspection::Candidate,
    settings::{EffectiveSettings, Flag},
};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub run: RunId,
    pub repository: RepositoryId,
    pub target: Target,
    pub base: CommitId,
    pub head: CommitId,
}

pub fn branch(run: RunId, repository: RepositoryId) -> String {
    format!("axiom/run-{run}-{repository}")
}

impl Destination {
    pub fn branch(&self) -> String {
        branch(self.run, self.repository)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ci {
    Unavailable,
    Pending,
    Failed,
    Passed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullState {
    Draft,
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: NonZeroU64,
    pub head: CommitId,
    pub state: PullState,
}

/// The forge must attest the exact repository and ref names, a unique
/// matching PR (including closed PRs), and CI for the observed branch SHA.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    pub base: CommitId,
    pub branch: Option<CommitId>,
    pub pull: Option<Pull>,
    pub ci: Ci,
    pub permitted: bool,
    pub rules_pass: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Push,
    Create,
    Merge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Block {
    Stale,
    Permission,
    Review,
    Findings,
    Checks,
    Ci,
    Rules,
    Policy,
    Draft,
    Closed,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Apply(Effect),
    Blocked(Block),
    Merged,
}

/// Borrowed from current local attestations. Consent covers this destination
/// and candidate only. A pending or failed review remains unresolved even
/// when independent review has since been disabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence<'a> {
    pub candidate: &'a Candidate,
    pub frozen: &'a EffectiveSettings,
    pub current: &'a EffectiveSettings,
    pub project_opt_in: bool,
    pub reviewed: Option<&'a Candidate>,
    pub clear: bool,
    pub unresolved: bool,
    pub authorized: bool,
}

impl Evidence<'_> {
    fn review_required(&self) -> bool {
        [self.frozen, self.current].iter().any(|s| {
            s.flags
                .get(&Flag::IndependentReview)
                .is_none_or(|f| f.value)
        })
    }

    /// Local evidence is identical at preview and dispatch. Only the latter
    /// can attest current forge permissions, branch rules and CI.
    fn local_gates(&self, repository: RepositoryId) -> Result<Gates<'_>, Block> {
        if self.unresolved {
            return Err(Block::Unknown);
        }
        let candidate = self.candidate;
        let head = candidate.vector.get(&repository).ok_or(Block::Stale)?;
        // A repair may have removed the repository's entire patch while its
        // checks and commits still contribute to the graph.
        let change = candidate.changes.get(&repository).ok_or(Block::Stale)?;
        if change.diff.is_empty() || candidate.validate().is_err() {
            return Err(Block::Checks);
        }
        let review = match self.reviewed {
            Some(reviewed) if reviewed != candidate => return Err(Block::Stale),
            Some(_) => Review::Passed(head),
            None if self.review_required() => return Err(Block::Review),
            None => Review::NotRequired,
        };
        if !self.clear {
            return Err(Block::Findings);
        }
        Ok(Gates {
            candidate: head,
            verified: Some(head),
            required_criteria_verified: true,
            blocking_findings_resolved: self.clear,
            review,
            effects_resolved: !self.unresolved,
            destination_allowed: self.authorized,
            branch_rules_pass: true,
        })
    }

    fn allows(&self, effect: Effect, gates: Gates<'_>) -> bool {
        let action = match effect {
            Effect::Merge => Action::Merge {
                gates,
                project_opt_in: self.project_opt_in,
            },
            Effect::Push | Effect::Create => Action::PullRequest(gates),
        };
        [self.frozen, self.current].iter().all(|settings| {
            let policy = Policy {
                settings,
                permitted: gates.destination_allowed,
                paid_usage_allowed_or_unused: true,
                within_limits: true,
                material_ambiguity: false,
            };
            match policy.evaluate(action) {
                Outcome::Continue => true,
                // Explicit publication consent covers confirmation of PR creation only.
                Outcome::Confirm => effect != Effect::Merge && self.authorized,
                _ => false,
            }
        })
    }

    pub fn release(&self, repository: RepositoryId, base_branch: String) -> Result<Release, Error> {
        let candidate = self.candidate;
        let change = candidate.changes.get(&repository).ok_or(Error::Stale)?;
        if change.diff.is_empty() {
            return Err(Error::InvalidCandidate);
        }
        let gates = self.local_gates(repository);
        Ok(Release {
            run: candidate.run,
            repository,
            sequence: candidate.sequence,
            base: change.base.clone(),
            head: candidate
                .vector
                .get(&repository)
                .ok_or(Error::Stale)?
                .clone(),
            base_branch,
            review_required: self.review_required(),
            auto_merge: gates.is_ok_and(|g| self.allows(Effect::Merge, g)),
            block: gates.err(),
        })
    }
}

fn pinned(remote: &Remote, original_pr: Option<NonZeroU64>) -> bool {
    original_pr.is_none_or(|id| remote.pull.as_ref().is_some_and(|p| p.number == id))
}

/// Acknowledgement is independent of permission for a future action. GitHub
/// can advance the base and remove the source branch during a successful merge.
pub fn observed(
    effect: Effect,
    dest: &Destination,
    remote: &Remote,
    original_pr: Option<NonZeroU64>,
) -> bool {
    if !pinned(remote, original_pr) || remote.pull.as_ref().is_some_and(|p| p.head != dest.head) {
        return false;
    }
    let merged = remote
        .pull
        .as_ref()
        .is_some_and(|p| p.state == PullState::Merged);
    let pushed = remote.base == dest.base && remote.branch.as_ref() == Some(&dest.head);
    match effect {
        // An update to the original PR can be merged before push readback.
        Effect::Push => pushed || (merged && original_pr.is_some()),
        // A person may have merged the new PR before the first readback.
        Effect::Create => merged || (pushed && remote.pull.is_some()),
        Effect::Merge => merged && original_pr.is_some(),
    }
}

/// The lease is the last authorized old head, never inferred from readback.
/// An absent lease allows a new branch or reuse of the exact approved head.
pub fn decide(
    e: &Evidence<'_>,
    dest: &Destination,
    remote: &Remote,
    expected_branch: Option<&CommitId>,
    original_pr: Option<NonZeroU64>,
) -> Decision {
    use Decision::{Apply, Blocked, Merged};
    let candidate = e.candidate;
    if candidate.run != dest.run
        || candidate.vector.get(&dest.repository) != Some(&dest.head)
        || candidate.changes.get(&dest.repository).map(|c| &c.base) != Some(&dest.base)
        || dest.target.base() == dest.branch()
        || !pinned(remote, original_pr)
    {
        return Blocked(Block::Stale);
    }
    if let Some(pull) = &remote.pull {
        if pull.state == PullState::Merged {
            return if pull.head == dest.head {
                Merged
            } else {
                Blocked(Block::Stale)
            };
        }
        if remote.branch.as_ref() != Some(&pull.head) {
            return Blocked(Block::Stale);
        }
        match pull.state {
            PullState::Closed => return Blocked(Block::Closed),
            PullState::Draft => return Blocked(Block::Draft),
            _ => {}
        }
    }
    let pushed = remote.branch.as_ref() == Some(&dest.head);
    if remote.base != dest.base || (!pushed && remote.branch.as_ref() != expected_branch) {
        return Blocked(Block::Stale);
    }
    if !e.authorized || !remote.permitted {
        return Blocked(Block::Permission);
    }
    let mut gates = match e.local_gates(dest.repository) {
        Ok(gates) => gates,
        Err(block) => return Blocked(block),
    };
    let effect = if !pushed {
        Effect::Push
    } else if remote.ci != Ci::Passed {
        return Blocked(Block::Ci);
    } else if remote.pull.is_none() {
        Effect::Create
    } else if !remote.rules_pass {
        return Blocked(Block::Rules);
    } else {
        Effect::Merge
    };
    gates.destination_allowed = e.authorized && remote.permitted;
    gates.branch_rules_pass = effect != Effect::Merge || remote.rules_pass;
    if e.allows(effect, gates) {
        Apply(effect)
    } else {
        Blocked(Block::Policy)
    }
}

#[cfg(test)]
mod tests;
