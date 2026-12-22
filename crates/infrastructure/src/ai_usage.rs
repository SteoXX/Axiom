//! Admission and reporting use the same view of the existing reservations.
use axiom_engine::{
    analytics::{Budget, Role, Start},
    history::Error,
    ids::RunId,
    settings::Limit,
};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

pub(super) struct Policy {
    pub limits: BTreeMap<Limit, u16>,
    pub reserve_review: bool,
    pub requires_tokens: bool,
}

impl Policy {
    fn limit(&self, key: Limit) -> Option<u64> {
        key.ai_value(self.limits[&key])
    }

    fn max_prompt_bytes(&self) -> Option<u64> {
        self.limit(Limit::PromptKiB).map(|kib| kib * 1024)
    }

    pub fn allows_prompt(&self, prompt_bytes: Option<u64>) -> bool {
        self.max_prompt_bytes()
            .is_none_or(|limit| prompt_bytes.is_some_and(|bytes| bytes <= limit))
    }
}

/// A deadline constrains subsequent admissions. It makes no claim to cancel
/// a turn already sent to T3. The persisted clock origin survives restart.
async fn elapsed_seconds(db: &mut SqliteConnection, key: &str) -> Result<u64, Error> {
    let seconds: i64 =
        sqlx::query_scalar("SELECT max(0,unixepoch()-unixepoch(created)) FROM runs WHERE run_id=?")
            .bind(key)
            .fetch_one(db)
            .await
            .map_err(|_| Error::Storage)?;
    seconds.try_into().map_err(|_| Error::Storage)
}

pub(super) struct Admission {
    policy: Policy,
    within_deadline: bool,
    all: u64,
    per_role: BTreeMap<Role, u64>,
}

impl Admission {
    pub async fn current(db: &mut SqliteConnection, run: RunId) -> Result<Self, Error> {
        let limits = crate::history::run_limits(db, run).await?;
        Self::read(db, run, limits.ai).await
    }

    pub fn caps_prompt(&self) -> bool {
        self.policy.max_prompt_bytes().is_some()
    }

    pub async fn read(
        db: &mut SqliteConnection,
        run: RunId,
        policy: Policy,
    ) -> Result<Self, Error> {
        let within_deadline = match policy.limit(Limit::AiMinutes) {
            Some(minutes) => elapsed_seconds(db, &run.to_string()).await? < minutes * 60,
            None => true,
        };
        let mut a = Self {
            policy,
            within_deadline,
            all: 0,
            per_role: BTreeMap::new(),
        };
        if !a.policy.requires_tokens
            && a.within_deadline
            && [
                Limit::AiStarts,
                Limit::PlanningStarts,
                Limit::WorkerStarts,
                Limit::RepairStarts,
                Limit::ReviewStarts,
                Limit::ClarificationStarts,
            ]
            .iter()
            .any(|&key| a.policy.limit(key).is_some())
        {
            let counts: Vec<(String, i64)> = sqlx::query_as(
                "SELECT json_quote(role),count(*) FROM ai_reservations
                 WHERE run_id=? GROUP BY role",
            )
            .bind(run.to_string())
            .fetch_all(db)
            .await
            .map_err(|_| Error::Storage)?;
            for (role, n) in counts {
                let role = serde_json::from_str(&role).map_err(|_| Error::Storage)?;
                let n = u64::try_from(n).map_err(|_| Error::Storage)?;
                a.all = a.all.checked_add(n).ok_or(Error::Storage)?;
                a.per_role.insert(role, n);
            }
        }
        Ok(a)
    }

    fn spent(&self, role: Role) -> u64 {
        self.per_role.get(&role).copied().unwrap_or_default()
    }

    /// The caller includes the new reservation if its durable row has not
    /// already been appended. All configured totals conservatively consume
    /// uncertain and proven-unsent reservations.
    pub fn allows(&self, role: Role, additional: u64) -> bool {
        let reserve = u64::from(self.policy.reserve_review && role != Role::Review);
        self.within_deadline
            // The qualified T3 CLI cannot establish token coverage or cap a
            // turn. Do not silently downgrade an enforced policy to an alert.
            && !self.policy.requires_tokens
            && self.policy.limit(Limit::AiStarts).is_none_or(|max|
                self.all.saturating_add(additional).saturating_add(reserve) <= max)
            && self.policy.limit(role.limit()).is_none_or(|max|
                self.spent(role).saturating_add(additional) <= max)
            && (reserve == 0 || self.policy.limit(Limit::ReviewStarts)
                .is_none_or(|max| self.spent(Role::Review) < max))
    }

    pub fn allows_prompt(&self, prompt_bytes: Option<u64>) -> bool {
        self.policy.allows_prompt(prompt_bytes)
    }
}

pub(super) async fn budget(
    db: &mut SqliteConnection,
    key: &str,
    policy: Policy,
    starts: &[Start],
) -> Result<Budget, Error> {
    let mut subtotal = 0u64;
    let mut complete = Some(0u64);
    let mut observed = false;
    let mut counts = BTreeMap::<Role, u64>::new();
    for start in starts {
        *counts.entry(start.role).or_default() += 1;
        let actual = start.measurement.filter(|m| !m.simulated);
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
            let max = policy.limit(role.limit())?;
            Some((
                role,
                max.saturating_sub(counts.get(&role).copied().unwrap_or_default()),
            ))
        })
        .collect();
    let threshold = policy.limit(Limit::TokenWarningK).map(|k| k * 1_000);
    let remaining_minutes = match policy.limit(Limit::AiMinutes) {
        Some(limit) => Some(
            (limit * 60)
                .saturating_sub(elapsed_seconds(db, key).await?)
                .div_ceil(60),
        ),
        None => None,
    };
    Ok(Budget {
        remaining_starts: policy
            .limit(Limit::AiStarts)
            .map(|limit| limit.saturating_sub(starts.len() as u64)),
        remaining_by_role,
        independent_review_reserved: policy.reserve_review,
        requires_tokens: policy.requires_tokens,
        token_warning: threshold,
        observed_tokens: complete,
        token_warning_reached: observed && threshold.is_some_and(|target| subtotal >= target),
        remaining_minutes,
        max_prompt_bytes: policy.max_prompt_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slot_remains_for_review_and_never_admits_a_replacement_worker() {
        let mut policy = Policy {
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
        let mut a = Admission {
            policy,
            within_deadline: true,
            all: 2,
            per_role: [(Role::Planning, 1), (Role::Worker, 1)].into(),
        };
        assert!(!a.allows(Role::Worker, 1));
        assert!(!a.allows(Role::Repair, 1));
        assert!(a.allows(Role::Worker, 0));
        assert!(a.allows(Role::Review, 1));
        assert!(a.allows_prompt(Some(8192)));
        assert!(!a.allows_prompt(Some(8193)));
        assert!(!a.allows_prompt(None));
        a.policy.limits.insert(Limit::AiStarts, 4);
        a.per_role.insert(Role::Review, 1);
        a.all += 1;
        assert!(!a.allows(Role::Repair, 1));
        assert!(!a.allows(Role::Review, 1));
        a.policy.limits.insert(Limit::ReviewStarts, 2);
        assert!(a.allows(Role::Review, 1));
        a.within_deadline = false;
        assert!(!a.allows(Role::Review, 1));
    }
}
