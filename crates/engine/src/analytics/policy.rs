//! Decide usage limits and summarize evidence independently of storage and transport.
use super::{Budget, Role, Start};
use crate::settings::{EffectiveSettings, Flag, Limit, Settings, independent_review_required};
use std::collections::BTreeMap;

pub struct UsagePolicy {
    pub limits: BTreeMap<Limit, u16>,
    pub reserve_review: bool,
    pub requires_tokens: bool,
}

impl UsagePolicy {
    pub fn from_settings(frozen: &EffectiveSettings, current: &EffectiveSettings) -> Self {
        Self {
            limits: Limit::AI
                .into_iter()
                .filter_map(|key| frozen.limits.get(&key).map(|&entry| (key, entry.value)))
                .collect(),
            reserve_review: independent_review_required(frozen, current),
            requires_tokens: frozen
                .flags
                .get(&Flag::RequireTokenAccounting)
                .is_some_and(|flag| flag.value),
        }
    }

    /// Apply one later preference revision. Returning to a less restrictive
    /// value cannot restore authority on this run. Compare inherited layers
    /// without its NextRun override to preserve intentionally frozen choices.
    pub fn tighten(&mut self, before: &Settings, after: &Settings) {
        for key in Limit::AI {
            if key == Limit::TokenWarningK {
                continue;
            }
            let mut tightened = u16::MAX;
            if after.inherited_limit(key) < before.inherited_limit(key) {
                tightened = after.inherited_limit(key);
            }
            if after.hard_ceiling(key) < before.hard_ceiling(key) {
                tightened = tightened.min(after.hard_ceiling(key));
            }
            if tightened != u16::MAX {
                let cap = self.limits.entry(key).or_insert(u16::MAX);
                *cap = (*cap).min(tightened);
            }
        }
        let enabled = |flag| !before.requested_flag(flag).value && after.requested_flag(flag).value;
        self.reserve_review |= enabled(Flag::IndependentReview);
        self.requires_tokens |= enabled(Flag::RequireTokenAccounting);
    }

    /// A voluntary review can discover a blocker. A subsequent correction
    /// invalidates the old assessment and must leave room for a fresh one.
    pub fn apply_workflow(
        &mut self,
        workflow: crate::history::Workflow,
        automated: bool,
        fixed_repair: bool,
        product: bool,
        review_started: bool,
    ) {
        self.reserve_review = workflow == crate::history::Workflow::Planning
            && (self.reserve_review || automated || fixed_repair || product || review_started);
    }

    fn limit(&self, key: Limit) -> Option<u64> {
        self.limits.get(&key).and_then(|&value| key.ai_value(value))
    }

    fn max_prompt_bytes(&self) -> Option<u64> {
        self.limit(Limit::PromptKiB).map(|kib| kib * 1024)
    }

    pub fn caps_duration(&self) -> bool {
        self.limit(Limit::AiMinutes).is_some()
    }

    fn seconds_left(&self, elapsed_secs: Option<u64>) -> Option<u64> {
        Some((self.limit(Limit::AiMinutes)? * 60).saturating_sub(elapsed_secs?))
    }

    fn may_start(&self, elapsed_secs: Option<u64>) -> bool {
        // The qualified T3 CLI cannot establish token coverage or cap a
        // turn. Do not silently downgrade an enforced policy to an alert.
        !self.requires_tokens
            && (!self.caps_duration() || self.seconds_left(elapsed_secs).is_some_and(|s| s > 0))
    }

    pub fn needs_counts(&self, elapsed_secs: Option<u64>) -> bool {
        self.may_start(elapsed_secs)
            && (self.limit(Limit::AiStarts).is_some()
                || Role::ALL
                    .iter()
                    .any(|role| self.limit(role.limit()).is_some()))
    }

    pub fn allows_prompt(&self, prompt_bytes: Option<u64>) -> bool {
        self.max_prompt_bytes()
            .is_none_or(|limit| prompt_bytes.is_some_and(|bytes| bytes <= limit))
    }

    pub fn budget(&self, elapsed_secs: Option<u64>, starts: &[Start]) -> Budget {
        let mut subtotal = 0u64;
        let mut complete = Some(0u64);
        let mut observed = false;
        let mut actual_or_unclassified = false;
        let mut counts = BTreeMap::<Role, u64>::new();
        for start in starts {
            *counts.entry(start.role).or_default() += 1;
            let actual = start.measurement;
            if actual.is_some_and(|m| m.simulated) {
                continue;
            }
            actual_or_unclassified = true;
            complete = complete.and_then(|total| total.checked_add(actual?.tokens()?));
            if let Some(m) = actual {
                for amount in [m.input, m.output].into_iter().flatten() {
                    subtotal = subtotal.saturating_add(amount);
                    observed = true;
                }
            }
        }
        let remaining_by_role = Role::ALL
            .into_iter()
            .filter_map(|role| {
                let max = self.limit(role.limit())?;
                Some((
                    role,
                    max.saturating_sub(counts.get(&role).copied().unwrap_or_default()),
                ))
            })
            .collect();
        let threshold = self.limit(Limit::TokenWarningK).map(|k| k * 1_000);
        let remaining_minutes = self
            .seconds_left(elapsed_secs)
            .map(|seconds| seconds.div_ceil(60));
        Budget {
            remaining_starts: self
                .limit(Limit::AiStarts)
                .map(|limit| limit.saturating_sub(starts.len() as u64)),
            remaining_by_role,
            independent_review_reserved: self.reserve_review,
            requires_tokens: self.requires_tokens,
            token_warning: threshold,
            observed_tokens: (actual_or_unclassified || starts.is_empty())
                .then_some(complete)
                .flatten(),
            token_warning_reached: observed && threshold.is_some_and(|target| subtotal >= target),
            remaining_minutes,
            max_prompt_bytes: self.max_prompt_bytes(),
        }
    }
}

pub struct UsageAdmission {
    policy: UsagePolicy,
    elapsed_secs: Option<u64>,
    per_role: BTreeMap<Role, u64>,
}

impl UsageAdmission {
    pub fn new(
        policy: UsagePolicy,
        elapsed_secs: Option<u64>,
        per_role: BTreeMap<Role, u64>,
    ) -> Self {
        Self {
            policy,
            elapsed_secs,
            per_role,
        }
    }

    pub fn require_review(&mut self) {
        self.policy.reserve_review = true;
    }

    fn spent(&self, role: Role) -> u64 {
        self.per_role.get(&role).copied().unwrap_or_default()
    }

    /// The caller includes the new reservation if its durable row has not
    /// already been appended. All configured totals conservatively consume
    /// uncertain and proven-unsent reservations.
    pub fn allows(&self, role: Role, additional: u64) -> bool {
        let reserve = u64::from(self.policy.reserve_review && role != Role::Review);
        self.policy.may_start(self.elapsed_secs)
            && self.policy.limit(Limit::AiStarts).is_none_or(|max| {
                let spent = self
                    .per_role
                    .values()
                    .copied()
                    .fold(0u64, u64::saturating_add);
                spent.saturating_add(additional).saturating_add(reserve) <= max
            })
            && self
                .policy
                .limit(role.limit())
                .is_none_or(|max| self.spent(role).saturating_add(additional) <= max)
            && (reserve == 0
                || self
                    .policy
                    .limit(Limit::ReviewStarts)
                    .is_none_or(|max| self.spent(Role::Review) < max))
    }

    pub fn caps_prompt(&self) -> bool {
        self.policy.max_prompt_bytes().is_some()
    }

    pub fn allows_prompt(&self, prompt_bytes: Option<u64>) -> bool {
        self.policy.allows_prompt(prompt_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_tokens_do_not_change_real_totals_or_trigger_warnings() {
        use crate::analytics::Measurement;
        let policy = UsagePolicy {
            limits: [(Limit::TokenWarningK, 1)].into(),
            reserve_review: false,
            requires_tokens: false,
        };
        let start = |measurement| Start {
            role: Role::Worker,
            task: None,
            operation: None,
            plan_revision: None,
            agent: None,
            agent_id: None,
            agent_revision: None,
            requested: None,
            binding: None,
            measurement,
            elapsed_secs: None,
            prepared_prompt_bytes: None,
            retry: None,
            continuation: false,
            reserved: true,
        };
        let simulated = start(Some(Measurement {
            input: Some(5_000),
            output: Some(200),
            simulated: true,
            ..Default::default()
        }));
        let actual = start(Some(Measurement {
            input: Some(300),
            output: Some(30),
            ..Default::default()
        }));
        let unclassified = start(None);
        assert_eq!(policy.budget(None, &[]).observed_tokens, Some(0));
        let only_simulated = policy.budget(None, std::slice::from_ref(&simulated));
        assert_eq!(only_simulated.observed_tokens, None);
        assert!(!only_simulated.token_warning_reached);
        let mixed = policy.budget(None, &[actual.clone(), simulated.clone()]);
        assert_eq!(mixed.observed_tokens, Some(330));
        assert!(!mixed.token_warning_reached);
        let incomplete = policy.budget(None, &[actual, simulated, unclassified]);
        assert_eq!(incomplete.observed_tokens, None);
        assert!(!incomplete.token_warning_reached);
    }

    #[test]
    fn one_slot_remains_for_review_and_never_admits_a_replacement_worker() {
        let mut policy = UsagePolicy {
            limits: Limit::AI
                .into_iter()
                .map(|limit| (limit, u16::MAX))
                .collect(),
            requires_tokens: false,
            reserve_review: true,
        };
        policy.limits.insert(Limit::AiStarts, 3);
        policy.limits.insert(Limit::ReviewStarts, 1);
        policy.limits.insert(Limit::PromptKiB, 8);
        let mut a = UsageAdmission::new(
            policy,
            None,
            [(Role::Planning, 1), (Role::Worker, 1)].into(),
        );
        assert!(!a.allows(Role::Worker, 1));
        assert!(!a.allows(Role::Repair, 1));
        assert!(a.allows(Role::Worker, 0));
        assert!(a.allows(Role::Review, 1));
        assert!(a.allows_prompt(Some(8192)));
        assert!(!a.allows_prompt(Some(8193)));
        assert!(!a.allows_prompt(None));
        a.policy.limits.insert(Limit::AiStarts, 4);
        a.per_role.insert(Role::Review, 1);
        assert!(!a.allows(Role::Repair, 1));
        assert!(!a.allows(Role::Review, 1));
        a.policy.limits.insert(Limit::ReviewStarts, 2);
        assert!(a.allows(Role::Review, 1));
        a.policy.limits.insert(Limit::AiMinutes, 1);
        a.elapsed_secs = Some(60);
        assert!(!a.allows(Role::Review, 1));
    }
}
