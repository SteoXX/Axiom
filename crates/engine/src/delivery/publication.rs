//! Publication of a reviewed graph. A decision authorizes at most one effect.
//! The caller journals it before dispatch and reconciles it before deciding again.
use super::Target;
use crate::{
    decisions::{Action, Gates, Outcome, Policy, Review},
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

impl Destination {
    pub fn branch(&self) -> String {
        format!("axiom/run-{}-{}", self.run, self.repository)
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
        Effect::Push => pushed,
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
    if e.unresolved {
        return Blocked(Block::Unknown);
    }
    // Candidate validation proves coverage of every approved criterion and
    // passing mandatory commands on the corresponding slices of the vector.
    if candidate.validate().is_err() {
        return Blocked(Block::Checks);
    }
    let policies = [e.frozen, e.current];
    let needs_review = policies.iter().any(|s| {
        s.flags
            .get(&Flag::IndependentReview)
            .is_none_or(|f| f.value)
    });
    let review = match e.reviewed {
        Some(reviewed) if reviewed != candidate => return Blocked(Block::Stale),
        Some(_) => Review::Passed(&dest.head),
        None if needs_review => return Blocked(Block::Review),
        None => Review::NotRequired,
    };
    if !e.clear {
        return Blocked(Block::Findings);
    }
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
    let gates = Gates {
        candidate: &dest.head,
        verified: candidate.vector.get(&dest.repository),
        required_criteria_verified: true,
        blocking_findings_resolved: e.clear,
        review,
        effects_resolved: !e.unresolved,
        destination_allowed: e.authorized && remote.permitted,
        branch_rules_pass: effect != Effect::Merge || remote.rules_pass,
    };
    for settings in policies {
        let policy = Policy {
            settings,
            permitted: remote.permitted,
            paid_usage_allowed_or_unused: true,
            within_limits: true,
            material_ambiguity: false,
        };
        let action = match effect {
            Effect::Merge => Action::Merge {
                gates,
                project_opt_in: e.project_opt_in,
            },
            Effect::Push | Effect::Create => Action::PullRequest(gates),
        };
        match policy.evaluate(action) {
            Outcome::Continue => {}
            // Explicit publication consent covers confirmation of PR creation only.
            Outcome::Confirm if effect != Effect::Merge && e.authorized => {}
            _ => return Blocked(Block::Policy),
        }
    }
    Apply(effect)
}

#[cfg(test)]
mod tests;
