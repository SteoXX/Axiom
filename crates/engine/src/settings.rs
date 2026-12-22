//! Preferences are overridable. Hard ceilings are applied after precedence.
use crate::decisions::Autonomy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Limit {
    GlobalAgents,
    ProjectAgents,
    RepairCycles,
    Attempts,
    Depth,
    AiStarts,
    PlanningStarts,
    WorkerStarts,
    RepairStarts,
    ReviewStarts,
    ClarificationStarts,
    AiMinutes,
    PromptKiB,
    TokenWarningK,
}

impl Limit {
    pub const ALL: [Self; 14] = [
        Self::GlobalAgents,
        Self::ProjectAgents,
        Self::RepairCycles,
        Self::Attempts,
        Self::Depth,
        Self::AiStarts,
        Self::PlanningStarts,
        Self::WorkerStarts,
        Self::RepairStarts,
        Self::ReviewStarts,
        Self::ClarificationStarts,
        Self::AiMinutes,
        Self::PromptKiB,
        Self::TokenWarningK,
    ];

    /// Absent and the maximum represent an unconfigured AI limit.
    pub const AI: [Self; 9] = [
        Self::AiStarts,
        Self::PlanningStarts,
        Self::WorkerStarts,
        Self::RepairStarts,
        Self::ReviewStarts,
        Self::ClarificationStarts,
        Self::AiMinutes,
        Self::PromptKiB,
        Self::TokenWarningK,
    ];

    pub fn ai_value(self, value: u16) -> Option<u64> {
        (value != u16::MAX).then_some(u64::from(value))
    }

    pub(crate) fn builtin(self) -> u16 {
        match self {
            Self::GlobalAgents => 5,
            Self::ProjectAgents | Self::RepairCycles => 3,
            Self::Attempts | Self::Depth => 2,
            Self::AiStarts
            | Self::PlanningStarts
            | Self::WorkerStarts
            | Self::RepairStarts
            | Self::ReviewStarts
            | Self::ClarificationStarts
            | Self::AiMinutes
            | Self::PromptKiB
            | Self::TokenWarningK => u16::MAX,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum Flag {
    IndependentReview,
    CosmeticFixes,
    AutomaticMerge,
    ConfirmEveryPlan,
    RetainFailed,
    WaitForQuota,
    RequireTokenAccounting,
}

impl Flag {
    pub const ALL: [Self; 7] = [
        Self::IndependentReview,
        Self::CosmeticFixes,
        Self::AutomaticMerge,
        Self::ConfirmEveryPlan,
        Self::RetainFailed,
        Self::WaitForQuota,
        Self::RequireTokenAccounting,
    ];
    fn builtin(self) -> bool {
        !matches!(
            self,
            Self::CosmeticFixes
                | Self::AutomaticMerge
                | Self::ConfirmEveryPlan
                | Self::RequireTokenAccounting
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overrides {
    pub limits: BTreeMap<Limit, u16>,
    pub flags: BTreeMap<Flag, bool>,
    pub autonomy: Option<Autonomy>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scope {
    User,
    Project,
    NextRun,
    Ceilings,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Box<crate::profiles::Pins>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<Box<crate::routing::Policy>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routing_history: Vec<crate::routing::History>,
    pub revision: i64,
    pub user: Overrides,
    pub project: Overrides,
    pub next_run: Overrides,
    pub ceilings: Overrides,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    BuiltIn,
    User,
    Project,
    Run,
    Ceiling,
    GlobalAgents,
    ProjectOptIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved<T> {
    pub value: T,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Box<crate::profiles::Pins>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<Box<crate::routing::Policy>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routing_history: Vec<crate::routing::History>,
    pub revision: i64,
    pub autonomy: Resolved<Autonomy>,
    pub limits: BTreeMap<Limit, Resolved<u16>>,
    pub flags: BTreeMap<Flag, Resolved<bool>>,
}

/// Publication retains the stronger of frozen and current review requirements.
/// A run override cannot waive the current delivery requirement by itself.
pub fn independent_review_required(
    frozen: &EffectiveSettings,
    current: &EffectiveSettings,
) -> bool {
    [frozen, current].into_iter().any(|settings| {
        settings
            .flags
            .get(&Flag::IndependentReview)
            .is_none_or(|flag| flag.value)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Invalid {
    ZeroConcurrency,
    InvalidScope,
}

impl Settings {
    pub fn layer(&self, scope: Scope) -> &Overrides {
        match scope {
            Scope::User => &self.user,
            Scope::Project => &self.project,
            Scope::NextRun => &self.next_run,
            Scope::Ceilings => &self.ceilings,
        }
    }

    pub fn replace(&mut self, scope: Scope, values: Overrides) {
        match scope {
            Scope::User => self.user = values,
            Scope::Project => self.project = values,
            Scope::NextRun => self.next_run = values,
            Scope::Ceilings => self.ceilings = values,
        }
    }

    fn resolve<T: Copy>(&self, builtin: T, pick: impl Fn(&Overrides) -> Option<T>) -> Resolved<T> {
        [
            (Source::Run, &self.next_run),
            (Source::Project, &self.project),
            (Source::User, &self.user),
        ]
        .into_iter()
        .find_map(|(source, prefs)| pick(prefs).map(|value| Resolved { value, source }))
        .unwrap_or(Resolved {
            value: builtin,
            source: Source::BuiltIn,
        })
    }

    /// Compare a single inherited preference across revisions. Run overrides,
    /// ceilings and other limits must not mask a change to this value.
    pub fn inherited_limit(&self, key: Limit) -> u16 {
        self.project
            .limits
            .get(&key)
            .or_else(|| self.user.limits.get(&key))
            .copied()
            .unwrap_or_else(|| key.builtin())
    }

    /// A newer hard ceiling can restrict a frozen run before its next effect.
    pub fn hard_ceiling(&self, key: Limit) -> u16 {
        self.ceilings.limits.get(&key).copied().unwrap_or_else(|| {
            if key == Limit::GlobalAgents {
                key.builtin()
            } else {
                u16::MAX
            }
        })
    }

    /// Preference before applying numeric ceilings, for explaining conflicts.
    pub fn requested_limit(&self, key: Limit) -> Resolved<u16> {
        self.resolve(key.builtin(), |p| p.limits.get(&key).copied())
    }

    /// The preference before enforcing explicit project merge consent.
    pub fn requested_flag(&self, key: Flag) -> Resolved<bool> {
        self.resolve(key.builtin(), |p| p.flags.get(&key).copied())
    }

    pub fn effective(&self) -> Result<EffectiveSettings, Invalid> {
        use Limit::*;
        if !self.ceilings.flags.is_empty() || self.ceilings.autonomy.is_some() {
            return Err(Invalid::InvalidScope);
        }
        for prefs in [&self.user, &self.project, &self.next_run, &self.ceilings] {
            if [GlobalAgents, ProjectAgents]
                .iter()
                .any(|key| prefs.limits.get(key) == Some(&0))
            {
                return Err(Invalid::ZeroConcurrency);
            }
        }
        let mut limits = BTreeMap::new();
        for key in Limit::ALL {
            let mut selected = self.requested_limit(key);
            // The profile owner's global budget applies to every project.
            // A narrower project or next-run request can still tighten it.
            if key == GlobalAgents
                && let Some(&global) = self.user.limits.get(&key)
                && selected.value > global
            {
                selected = Resolved {
                    value: global,
                    source: Source::User,
                };
            }
            let cap = self.hard_ceiling(key);
            if selected.value > cap {
                selected = Resolved {
                    value: cap,
                    source: Source::Ceiling,
                };
            }
            limits.insert(key, selected);
        }
        if limits[&ProjectAgents].value > limits[&GlobalAgents].value {
            limits.insert(
                ProjectAgents,
                Resolved {
                    value: limits[&GlobalAgents].value,
                    source: Source::GlobalAgents,
                },
            );
        }
        let mut flags = BTreeMap::new();
        for key in Flag::ALL {
            let mut selected = self.requested_flag(key);
            if key == Flag::AutomaticMerge
                && selected.value
                && self.project.flags.get(&key) != Some(&true)
            {
                selected = Resolved {
                    value: false,
                    source: Source::ProjectOptIn,
                };
            }
            flags.insert(key, selected);
        }
        let mut profiles = self.profiles.clone();
        if let Some(pins) = &mut profiles {
            for pin in pins.agents.values_mut() {
                pin.depth = pin.profile.definition.depth.min(limits[&Depth].value);
            }
        }
        Ok(EffectiveSettings {
            profiles,
            routing: self.routing.clone(),
            routing_history: self.routing_history.clone(),
            revision: self.revision,
            autonomy: self.resolve(Autonomy::default(), |p| p.autonomy),
            limits,
            flags,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Limit::*;

    #[test]
    fn run_override_cannot_waive_the_current_publication_review_requirement() {
        let mut settings = Settings::default();
        settings
            .next_run
            .flags
            .insert(Flag::IndependentReview, false);
        let frozen = settings.effective().unwrap();
        settings.next_run = Overrides::default();
        assert!(independent_review_required(
            &frozen,
            &settings.effective().unwrap()
        ));
        settings
            .project
            .flags
            .insert(Flag::IndependentReview, false);
        assert!(!independent_review_required(
            &frozen,
            &settings.effective().unwrap()
        ));
    }

    #[test]
    fn preferences_can_be_raised_but_ceilings_always_win() {
        let mut s = Settings::default();
        let defaults = s.effective().unwrap();
        assert_eq!(defaults.autonomy.value, Autonomy::Autonomous);
        assert_eq!(defaults.limits[&GlobalAgents].value, 5);
        assert_eq!(defaults.limits[&ProjectAgents].value, 3);
        s.user.limits.insert(ProjectAgents, 2);
        s.project.limits.insert(ProjectAgents, 3);
        assert_eq!(
            s.effective().unwrap().limits[&ProjectAgents],
            Resolved {
                value: 3,
                source: Source::Project
            }
        );
        s.next_run.limits.insert(ProjectAgents, 9);
        s.next_run.limits.insert(GlobalAgents, 12);
        let capped = s.effective().unwrap();
        assert_eq!(
            capped.limits[&GlobalAgents],
            Resolved {
                value: 5,
                source: Source::Ceiling
            }
        );
        assert_eq!(
            capped.limits[&ProjectAgents],
            Resolved {
                value: 5,
                source: Source::GlobalAgents
            }
        );
        s.ceilings.limits.insert(ProjectAgents, 1);
        s.ceilings.limits.insert(Attempts, 0);
        let stricter = s.effective().unwrap();
        assert_eq!(stricter.limits[&ProjectAgents].value, 1);
        assert_eq!(stricter.limits[&Attempts].value, 0);
        s.user.limits.insert(GlobalAgents, 0);
        assert_eq!(s.effective(), Err(Invalid::ZeroConcurrency));
    }

    #[test]
    fn global_preference_caps_both_project_and_next_run() {
        let mut settings = Settings::default();
        settings.user.limits.insert(GlobalAgents, 2);
        settings.project.limits.insert(GlobalAgents, 4);
        settings.next_run.limits.insert(GlobalAgents, 5);
        let limits = settings.effective().unwrap().limits;
        assert_eq!(
            limits[&GlobalAgents],
            Resolved {
                value: 2,
                source: Source::User
            }
        );
        assert_eq!(limits[&ProjectAgents].value, 2);
    }

    #[test]
    fn automatic_merge_requires_a_project_opt_in() {
        let mut s = Settings::default();
        let flag = Flag::AutomaticMerge;
        s.user.flags.insert(flag, true);
        s.next_run.flags.insert(flag, true);
        assert!(!s.effective().unwrap().flags[&flag].value);
        s.project.flags.insert(flag, true);
        assert!(s.effective().unwrap().flags[&flag].value);
        s.next_run.flags.insert(flag, false);
        assert!(!s.effective().unwrap().flags[&flag].value);
    }
}
