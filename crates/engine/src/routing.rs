//! A routing decision is reproducible from its own inputs. It does not grant
//! start authority: admission, current permissions and preflight still apply.
use crate::{
    ids::OperationId,
    linked::Target,
    planning::{Model, Revision, TaskId},
    profiles::{self, Billing, Pin, Slot},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Stale,
    Invalid,
    Missing,
    Storage,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Automatic,
    Economy,
    Balanced,
    Performance,
    MaximumQuality,
    Custom,
}

impl Mode {
    pub const ALL: [Self; 6] = [
        Self::Automatic,
        Self::Economy,
        Self::Balanced,
        Self::Performance,
        Self::MaximumQuality,
        Self::Custom,
    ];
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub revision: i64,
    pub mode: Mode,
    /// Custom is an ordered allowlist. It can only narrow an existing grant.
    pub order: Vec<Model>,
    pub allow_fallback: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Reason {
    Explicit,
    Preferred,
    Fallback,
    Ranked,
    LowerRank,
    NoEligible,
    Target,
    Adapter,
    Tools,
    Context,
    Access,
    Billing,
    Consent,
    Capacity,
    Quota,
    Policy,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Provider,
    History,
    Project,
}

/// Age at the time of selection. A missing measurement is never a zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    pub value: u64,
    pub source: Source,
    pub age_secs: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Adapter {
    Direct,
    T3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub model: Model,
    pub target: Target,
    pub adapter: Adapter,
    pub billing: Billing,
    /// None means configuration only. Some(true) indicates a successful
    /// adapter check, which cannot establish account-level model access.
    pub available: Option<bool>,
    pub access: Option<bool>,
    pub tools: bool,
    pub context_tokens: Option<u64>,
    pub capacity: Option<u16>,
    /// USD millionths per task.
    pub cost_micros: Option<Measurement>,
    /// Provider-reported remaining turns.
    pub quota_remaining: Option<Measurement>,
    pub latency_ms: Option<Measurement>,
    pub success_per_mille: Option<Measurement>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Scoring {
    /// Earlier schema-20 receipts predate task-aware ranking.
    #[default]
    Legacy,
    Standard,
    Integration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub target: Target,
    pub billing: Billing,
    pub paid_consent: bool,
    pub explicit: Option<Model>,
    pub preferred: Option<Model>,
    pub fallback: Option<Model>,
    pub context_tokens: Option<u64>,
    pub slots: u16,
    /// Rework and independent review give quality extra weight in Automatic.
    pub repair: bool,
    /// The approved task crosses repository boundaries, joins several
    /// predecessors or explicitly owns integration. No prompt inference.
    #[serde(default)]
    pub scoring: Scoring,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Alternative {
    pub model: Model,
    pub candidate: Candidate,
    pub reason: Reason,
    /// Lower is better. Ineligible choices have no rank.
    pub score: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub slot: Slot,
    pub policy: Policy,
    pub request: Request,
    pub alternatives: Vec<Alternative>,
    pub chosen: Option<Model>,
    pub reason: Reason,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Point {
    Planning(Revision),
    Worker {
        operation: OperationId,
        task: TaskId,
        fix: bool,
    },
    Review(OperationId),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub point: Point,
    pub decision: Decision,
}

// This order is part of the decision format, independent of discovery order.
const MODELS: [Model; 4] = [
    Model::SolMedium,
    Model::TerraHigh,
    Model::SolHigh,
    Model::AstraHigh,
];

impl Policy {
    pub fn validate(&self) -> Result<(), Error> {
        if self.revision < 0
            || self.order.len() > MODELS.len()
            || self.mode == Mode::Custom && self.order.is_empty()
            || self
                .order
                .iter()
                .enumerate()
                .any(|(i, m)| self.order[..i].contains(m))
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    /// The supported local subscription configuration, before discovery.
    /// No account-level model catalogue or usage estimate is implied.
    pub fn preview(&self, slot: Slot, pin: &Pin, explicit: Option<Model>) -> Decision {
        let d = &pin.profile.definition;
        let request = Request {
            target: match d.target {
                profiles::Target::Local => Target::Local,
                profiles::Target::Linked => Target::Linked(None),
            },
            billing: d.billing,
            paid_consent: false,
            explicit,
            preferred: d.preferred,
            fallback: d.fallback,
            context_tokens: None,
            slots: 1,
            repair: false,
            scoring: Scoring::Standard,
        };
        let candidates = MODELS.map(|model| Candidate {
            model,
            target: Target::Local,
            adapter: Adapter::T3,
            billing: Billing::Subscription,
            available: None,
            access: None,
            tools: d.local_permissions(),
            context_tokens: None,
            capacity: (d.budget == 0).then_some(0),
            cost_micros: None,
            quota_remaining: None,
            latency_ms: None,
            success_per_mille: None,
        });
        self.select(slot, request, candidates)
    }

    fn reject(&self, slot: Slot, r: Request, c: Candidate) -> Option<Reason> {
        if r.target != c.target || r.target == Target::Linked(None) {
            return Some(Reason::Target);
        }
        if c.available == Some(false)
            || r.target != Target::Local && (c.adapter != Adapter::T3 || c.available != Some(true))
        {
            return Some(Reason::Adapter);
        }
        if r.billing != c.billing {
            return Some(Reason::Billing);
        }
        if c.billing == Billing::Paid && !r.paid_consent {
            return Some(Reason::Consent);
        }
        if !c.tools {
            return Some(Reason::Tools);
        }
        if r.context_tokens
            .is_some_and(|n| c.context_tokens.is_none_or(|max| n > max))
        {
            return Some(Reason::Context);
        }
        if c.access == Some(false)
            || (c.billing == Billing::Paid
                || c.adapter == Adapter::Direct
                || c.target != Target::Local)
                && c.access.is_none()
        {
            return Some(Reason::Access);
        }
        if r.slots == 0 || c.capacity.is_some_and(|n| n < r.slots) {
            return Some(Reason::Capacity);
        }
        if c.quota_remaining.is_some_and(|q| q.value == 0) {
            return Some(Reason::Quota);
        }
        if slot != Slot::Planner && !matches!(c.model, Model::SolMedium | Model::TerraHigh) {
            return Some(Reason::Unsupported);
        }
        if self.validate().is_err()
            || self.mode == Mode::Custom && !self.order.contains(&c.model)
            || r.explicit.is_some_and(|m| m != c.model)
            || r.preferred.is_some_and(|m| {
                m != c.model
                    && !(self.allow_fallback && r.explicit.is_none() && r.fallback == Some(c.model))
            })
            || c.success_per_mille.is_some_and(|p| p.value > 1000)
        {
            return Some(Reason::Policy);
        }
        None
    }

    pub fn select(
        &self,
        slot: Slot,
        request: Request,
        candidates: impl IntoIterator<Item = Candidate>,
    ) -> Decision {
        let mut candidates: Vec<_> = candidates.into_iter().collect();
        candidates.sort_by_key(|c| MODELS.iter().position(|m| *m == c.model));
        let mut alternatives: Vec<_> = candidates
            .iter()
            .map(|&candidate| {
                let model = candidate.model;
                let reason = if candidates.iter().filter(|c| c.model == model).count() > 1 {
                    Some(Reason::Policy)
                } else {
                    self.reject(slot, request, candidate)
                };
                Alternative {
                    model,
                    candidate,
                    reason: reason.unwrap_or(Reason::LowerRank),
                    score: None,
                }
            })
            .collect();
        let eligible: Vec<_> = alternatives
            .iter()
            .filter(|a| a.reason == Reason::LowerRank)
            .map(|a| a.candidate)
            .collect();
        let mut winner = None;
        for a in &mut alternatives {
            if a.reason != Reason::LowerRank {
                continue;
            }
            let score = self.score(slot, request, a.candidate, &eligible);
            a.score = Some(score);
            if winner.is_none_or(|(_, best)| score < best) {
                winner = Some((a.model, score));
            }
        }
        let chosen = winner.map(|(model, _)| model);
        let mut reason = Reason::NoEligible;
        if let Some(selected) = alternatives.iter_mut().find(|a| Some(a.model) == chosen) {
            reason = if request.explicit.is_some() {
                Reason::Explicit
            } else if request.preferred == chosen {
                Reason::Preferred
            } else if request.preferred.is_some() {
                Reason::Fallback
            } else {
                Reason::Ranked
            };
            selected.reason = reason;
        }
        Decision {
            slot,
            policy: self.clone(),
            request,
            chosen,
            reason,
            alternatives,
        }
    }

    fn score(&self, slot: Slot, r: Request, c: Candidate, eligible: &[Candidate]) -> u16 {
        if let Some(preferred) = r.preferred {
            return u16::from(c.model != preferred);
        }
        // Compare ranks, never raw dollars against milliseconds. A missing
        // measurement anywhere omits that dimension for the whole comparison.
        let rank = |measure: fn(&Candidate) -> Option<Measurement>, high: bool| {
            if eligible.iter().any(|m| measure(m).is_none()) {
                return 0;
            }
            let value = measure(&c).unwrap().value;
            eligible
                .iter()
                .filter(|m| {
                    let other = measure(m).unwrap().value;
                    if high { other > value } else { other < value }
                })
                .count() as u16
        };
        let cost = rank(|m| m.cost_micros, false);
        let time = rank(|m| m.latency_ms, false);
        let quality = rank(|m| m.success_per_mille, true);
        match self.mode {
            Mode::Automatic
                if slot == Slot::Reviewer || r.repair || r.scoring == Scoring::Integration =>
            {
                quality * 4 + time
            }
            Mode::Automatic if slot == Slot::Worker && r.scoring == Scoring::Standard => {
                quality + time + cost
            }
            Mode::Automatic => quality * 2 + time + cost,
            Mode::Balanced => cost + time + quality,
            Mode::Economy => cost * 16 + quality * 4 + time,
            Mode::Performance => time * 16 + quality * 4 + cost,
            Mode::MaximumQuality => quality * 16 + time * 4 + cost,
            Mode::Custom => self.order.iter().position(|m| *m == c.model).unwrap() as u16,
        }
    }
}

impl Decision {
    pub fn for_task(mut self, task: &crate::planning::Task) -> Self {
        self.request.scoring = if task.role == crate::planning::Role::Integrator
            || task.dependencies.len() > 1
            || task.scopes.len() > 1
        {
            Scoring::Integration
        } else {
            Scoring::Standard
        };
        self.replay()
    }

    /// The caller supplies its observation clock. Never synthesize age
    /// from a missing timestamp or an apparent clock reversal.
    pub fn dated(mut self, history: &[History], now: Option<u64>) -> Self {
        for entry in &mut self.alternatives {
            let age = history
                .iter()
                .find(|h| {
                    h.slot == self.slot && h.repair == self.request.repair && h.model == entry.model
                })
                .and_then(|h| now?.checked_sub(h.observed_at));
            for metric in [
                &mut entry.candidate.latency_ms,
                &mut entry.candidate.success_per_mille,
            ]
            .into_iter()
            .flatten()
            {
                if metric.source == Source::History {
                    metric.age_secs = age;
                }
            }
        }
        self
    }

    pub fn replay(&self) -> Self {
        self.policy.select(
            self.slot,
            self.request,
            self.alternatives.iter().map(|a| a.candidate),
        )
    }

    /// Re-rank with fresh observations but exactly the same authorization.
    pub fn recheck(&self, candidates: impl IntoIterator<Item = Candidate>) -> Self {
        self.policy.select(self.slot, self.request, candidates)
    }

    /// A recovered dispatch may carry observations, but it must still be a
    /// permitted model for this exact profile, slot, target and billing class.
    pub fn admitted_by(&self, preview: &Self) -> bool {
        let request = Request {
            scoring: if self.request.scoring == Scoring::Legacy {
                Scoring::Legacy
            } else {
                preview.request.scoring
            },
            slots: self.request.slots,
            repair: self.request.repair,
            ..preview.request
        };
        self.slot == preview.slot
            && self.policy == preview.policy
            && self.request == request
            && self.chosen.is_some()
            && self.replay() == *self
            && preview
                .alternatives
                .iter()
                .any(|a| Some(a.model) == self.chosen && a.score.is_some())
    }

    pub fn profile(&self) -> Result<crate::clarification::Profile, crate::clarification::Error> {
        use crate::clarification::{Error, Profile};
        if self.request.target != Target::Local
            || self.request.billing != Billing::Subscription
            || self.replay() != *self
            || !self
                .alternatives
                .iter()
                .any(|a| Some(a.model) == self.chosen && a.candidate.adapter == Adapter::T3)
        {
            return Err(Error::Denied);
        }
        match self.chosen {
            Some(Model::SolMedium) => Ok(Profile::LocalCodex),
            Some(Model::TerraHigh) => Ok(Profile::TerraHigh),
            _ => Err(Error::ModelUnavailable),
        }
    }
}

/// Only successful inspection of the original operation establishes an
/// outcome. These are elapsed-to-result and completion statistics, not
/// token usage or an independent estimate of model quality.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub slot: Slot,
    pub repair: bool,
    pub model: Model,
    pub samples: u64,
    pub latency_ms: u64,
    pub success_per_mille: u64,
    pub observed_at: u64,
}

impl crate::settings::EffectiveSettings {
    /// Consent and dispatch use the same frozen comparison population.
    /// Wall time annotates the displayed measurements, never the ranking.
    pub fn routing_preview(
        &self,
        slot: Slot,
        explicit: Option<Model>,
        fix: bool,
    ) -> Option<Decision> {
        let pin = self.profiles.as_ref()?.agents.get(&slot)?;
        let policy = self.routing.as_deref()?;
        let mut preview = policy.preview(slot, pin, explicit);
        preview.request.repair = fix;
        let candidates =
            preview.alternatives.iter().map(|a| {
                let mut c = a.candidate;
                if let Some(h) = self.routing_history.iter().find(|h| {
                    h.slot == slot && h.repair == fix && h.model == a.model && h.samples >= 3
                }) {
                    let measured = |value| {
                        Some(Measurement {
                            value,
                            source: Source::History,
                            age_secs: None,
                        })
                    };
                    c.latency_ms = measured(h.latency_ms);
                    c.success_per_mille = measured(h.success_per_mille);
                }
                c
            });
        Some(preview.recheck(candidates))
    }
}
