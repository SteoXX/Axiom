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
    pub required_criteria_verified: bool,
    pub blocking_findings_resolved: bool,
    pub review: Review<'a>,
    pub effects_resolved: bool,
    pub destination_allowed: bool,
    pub branch_rules_pass: bool,
}

impl Gates<'_> {
    fn current(self) -> bool {
        self.verified == Some(self.candidate)
            && self.required_criteria_verified
            && self.blocking_findings_resolved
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
        let confirm_every_plan = self
            .settings
            .flags
            .get(&Flag::ConfirmEveryPlan)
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
                    || confirm_every_plan
                    || (mode == Autonomous && complex)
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

impl EffectiveSettings {
    /// A request can opt into following an automatically approved local plan.
    /// The actual proposal still has to pass its own impact assessment.
    pub fn permits_feature_automation(&self) -> bool {
        Policy {
            settings: self,
            permitted: true,
            paid_usage_allowed_or_unused: true,
            within_limits: true,
            material_ambiguity: false,
        }
        .evaluate(Action::Plan {
            complex: false,
            require_confirmation: false,
        }) == Outcome::Continue
    }
}
