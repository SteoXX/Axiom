use super::Autonomy;
use crate::{
    implementation::CommitId,
    settings::{EffectiveSettings, Flag},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review<'a> {
    NotRequired,
    Required,
    Passed(&'a CommitId),
}

/// Evidence is supplied by the verification boundary, never by a proposal.
/// A different or absent verified revision is a hard stop, even after consent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gates<'a> {
    pub candidate: &'a CommitId,
    pub verified: Option<&'a CommitId>,
    pub review: Review<'a>,
    pub effects_resolved: bool,
    pub destination_allowed: bool,
    pub branch_rules_pass: bool,
}

impl Gates<'_> {
    fn current(self) -> bool {
        self.verified == Some(self.candidate)
            && (self.review == Review::NotRequired || self.review == Review::Passed(self.candidate))
            && self.effects_resolved
            && self.destination_allowed
            && self.branch_rules_pass
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<'a> {
    Plan {
        complex: bool,
        require_confirmation: bool,
    },
    Routine,
    MajorStage,
    PullRequest(Gates<'a>),
    Merge {
        gates: Gates<'a>,
        project_opt_in: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Permission,
    PaidUsage,
    Limit,
    Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Blocked(Block),
    Clarify,
    Confirm,
    Continue,
}

/// An advisory gate for one action. No outcome grants a new permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy<'a> {
    pub settings: &'a EffectiveSettings,
    pub permitted: bool,
    pub paid_usage_allowed_or_unused: bool,
    pub within_limits: bool,
    pub material_ambiguity: bool,
}

impl Policy<'_> {
    pub fn evaluate(self, action: Action<'_>) -> Outcome {
        use Action::*;
        use Autonomy::*;
        use Outcome::*;
        if !self.permitted {
            return Blocked(Block::Permission);
        }
        if !self.paid_usage_allowed_or_unused {
            return Blocked(Block::PaidUsage);
        }
        if !self.within_limits {
            return Blocked(Block::Limit);
        }
        if let PullRequest(gates) | Merge { gates, .. } = action
            && !gates.current()
        {
            return Blocked(Block::Evidence);
        }
        if self.material_ambiguity {
            return Clarify;
        }
        let mode = self.settings.autonomy.value;
        let confirm_complex = self
            .settings
            .flags
            .get(&Flag::ConfirmComplex)
            .is_none_or(|f| f.value);
        let merge_allowed = self
            .settings
            .flags
            .get(&Flag::AutomaticMerge)
            .is_some_and(|f| f.value);
        let confirm = match action {
            Plan {
                complex,
                require_confirmation,
            } => {
                require_confirmation
                    || matches!(mode, Assisted | Supervised)
                    || (mode == Autonomous && complex && confirm_complex)
            }
            Routine => false,
            MajorStage => mode == Assisted,
            PullRequest(_) => matches!(mode, Assisted | Supervised),
            Merge { project_opt_in, .. } => {
                mode != FullAutonomous || !project_opt_in || !merge_allowed
            }
        };
        if confirm { Confirm } else { Continue }
    }
}
