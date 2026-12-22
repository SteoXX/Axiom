//! Run analytics are observations. Neither a reservation nor a verified turn
//! establishes a token count, a charge, or independent acceptance.
mod inputs;
mod measurement;
mod policy;
pub use policy::{UsageAdmission, UsagePolicy};
mod start;
use crate::{
    history::{Status, Workflow},
    ids::{RequestId, RunId},
    planning::Model,
};
pub use inputs::{Input, Inputs, Origin};
pub use measurement::Measurement;
use serde::{Deserialize, Serialize};
pub use start::{Budget, Role, Start, TurnBinding};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Missing,
    Stale,
    Invalid,
    Storage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Method {
    Measured,
    Estimated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveTime {
    pub seconds: u64,
    pub method: Method,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    pub revision: i64,
    pub active: Option<ActiveTime>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum Provider {
    Simulation,
    T3Codex,
    Unknown,
}

/// Amounts are sums across the entire group, never partial totals. Money is
/// expressed in millionths of a US dollar. Unknown is separate from zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Usage {
    pub provider: Provider,
    pub model: Option<Model>,
    pub reservations: u64,
    pub confirmed_turns: u64,
    pub tokens: Option<u64>,
    pub charged_micros: Option<u64>,
    pub estimated_micros: Option<u64>,
}

impl Usage {
    pub fn include(self, groups: &mut Vec<Self>) {
        let Some(total) = groups
            .iter_mut()
            .find(|t| t.provider == self.provider && t.model == self.model)
        else {
            groups.push(self);
            return;
        };
        fn sum(a: Option<u64>, b: Option<u64>) -> Option<u64> {
            a?.checked_add(b?)
        }
        total.reservations += self.reservations;
        total.confirmed_turns += self.confirmed_turns;
        total.tokens = sum(total.tokens, self.tokens);
        total.charged_micros = sum(total.charged_micros, self.charged_micros);
        total.estimated_micros = sum(total.estimated_micros, self.estimated_micros);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Run {
    pub run: RunId,
    pub request: Option<RequestId>,
    /// A legacy request UUID was reused for a different intent. Its public
    /// value remains visible, but only this run owns the disambiguated key.
    pub request_alias: bool,
    pub workflow: Workflow,
    pub status: Status,
    pub elapsed_secs: Option<u64>,
    pub work: Work,
    pub inputs: Option<Inputs>,
    pub interventions: u64,
    pub approvals: u64,
    pub retries: u64,
    pub fixes: u64,
    pub checks_passed: u64,
    pub checks_failed: u64,
    /// Only an independent acceptance verdict can populate this field.
    /// A check, model review, or published branch is not such a verdict.
    pub accepted: Option<bool>,
    pub providers: Vec<Usage>,
    pub starts: Vec<Start>,
    pub budget: Budget,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Report {
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Totals {
    pub runs: u64,
    pub operator_actions: Option<u64>,
    pub test_actions: Option<u64>,
    /// Subtotals for the two reported groups, with missing runs counted apart.
    pub measured_secs: Option<u64>,
    pub estimated_secs: Option<u64>,
    pub active_missing: u64,
    pub interventions: u64,
    pub approvals: u64,
    pub retries: u64,
    pub fixes: u64,
    pub checks_passed: u64,
    pub checks_failed: u64,
    pub providers: Vec<Usage>,
}

impl Report {
    pub fn totals(&self) -> Totals {
        let subtotal = |method| {
            let mut observed = self
                .runs
                .iter()
                .filter_map(|run| run.work.active)
                .filter(|t| t.method == method)
                .map(|t| t.seconds);
            let first = observed.next()?;
            observed.try_fold(first, u64::checked_add)
        };
        let mut totals = Totals {
            runs: self.runs.len() as u64,
            operator_actions: self
                .runs
                .iter()
                .map(|r| r.inputs.map(|i| i.operator_actions))
                .sum(),
            test_actions: self
                .runs
                .iter()
                .map(|r| r.inputs.map(|i| i.test_actions))
                .sum(),
            measured_secs: subtotal(Method::Measured),
            estimated_secs: subtotal(Method::Estimated),
            ..Totals::default()
        };
        for r in &self.runs {
            totals.active_missing += u64::from(r.work.active.is_none());
            totals.interventions += r.interventions;
            totals.approvals += r.approvals;
            totals.retries += r.retries;
            totals.fixes += r.fixes;
            totals.checks_passed += r.checks_passed;
            totals.checks_failed += r.checks_failed;
            for usage in &r.providers {
                usage.include(&mut totals.providers);
            }
        }
        totals
    }

    /// The export deliberately has no generic serialization path from Run.
    /// Do not add journal snapshots, identifiers, labels or arbitrary strings.
    pub fn export_json(&self) -> Result<String, Error> {
        #[derive(Serialize)]
        struct Export {
            schema_version: u8,
            units: Units,
            runs: Vec<Row>,
        }
        #[derive(Serialize)]
        struct Units {
            time: &'static str,
            money: &'static str,
            tokens: &'static str,
            counts: &'static str,
            bytes: &'static str,
            provider_duration: &'static str,
        }
        #[derive(Serialize)]
        struct Time {
            method: Method,
            seconds: u64,
        }
        #[derive(Serialize)]
        struct ProviderRow {
            provider: Provider,
            model: Option<&'static str>,
            reasoning_effort: Option<&'static str>,
            reservations: u64,
            confirmed_turns: u64,
            tokens: Option<u64>,
            charged_micros: Option<u64>,
            estimated_micros: Option<u64>,
        }
        impl From<&Usage> for ProviderRow {
            fn from(usage: &Usage) -> Self {
                let (model, reasoning_effort) = usage.model.map(model_pair).unzip();
                Self {
                    provider: usage.provider,
                    model,
                    reasoning_effort,
                    reservations: usage.reservations,
                    confirmed_turns: usage.confirmed_turns,
                    tokens: usage.tokens,
                    charged_micros: usage.charged_micros,
                    estimated_micros: usage.estimated_micros,
                }
            }
        }
        fn model_pair(model: Model) -> (&'static str, &'static str) {
            match model {
                Model::SolMedium => ("gpt-6.2-sol", "medium"),
                Model::SolHigh => ("gpt-6.2-sol", "high"),
                Model::TerraHigh => ("gpt-6.1-terra", "high"),
                Model::AstraHigh => ("gpt-6.3-astra", "high"),
            }
        }
        #[derive(Serialize)]
        struct Pair {
            model: &'static str,
            reasoning_effort: &'static str,
        }
        impl From<Model> for Pair {
            fn from(model: Model) -> Self {
                let (model, reasoning_effort) = model_pair(model);
                Self {
                    model,
                    reasoning_effort,
                }
            }
        }
        #[derive(Serialize)]
        struct MeasurementRow {
            echoed: bool,
            prompt_bytes: Option<u64>,
            response_bytes: Option<u64>,
            provider_duration_ms: Option<u64>,
            input_tokens: Option<u64>,
            cached_input_tokens: Option<u64>,
            uncached_input_tokens: Option<u64>,
            output_tokens: Option<u64>,
            reasoning_tokens: Option<u64>,
            tool_calls: Option<u64>,
            observed_configuration: Option<Pair>,
            observed_execution: Option<Pair>,
            simulated: bool,
        }
        impl From<Measurement> for MeasurementRow {
            fn from(m: Measurement) -> Self {
                Self {
                    echoed: m.echoed,
                    prompt_bytes: m.prompt_bytes,
                    response_bytes: m.response_bytes,
                    provider_duration_ms: m.duration_ms,
                    input_tokens: m.input,
                    cached_input_tokens: m.cached,
                    uncached_input_tokens: m.uncached(),
                    output_tokens: m.output,
                    reasoning_tokens: m.reasoning,
                    tool_calls: m.tool_calls,
                    observed_configuration: m.observed.map(Pair::from),
                    observed_execution: m.executed.map(Pair::from),
                    simulated: m.simulated,
                }
            }
        }
        #[derive(Serialize)]
        struct StartRow {
            role: Role,
            requested: Option<Pair>,
            reserved: bool,
            bound: bool,
            retry: Option<bool>,
            continuation: bool,
            journal_elapsed_seconds: Option<u64>,
            prepared_prompt_bytes: Option<u64>,
            observations: Option<MeasurementRow>,
        }
        impl From<&Start> for StartRow {
            fn from(start: &Start) -> Self {
                Self {
                    role: start.role,
                    requested: start.requested.map(Pair::from),
                    reserved: start.reserved,
                    bound: start.binding.is_some(),
                    retry: start.retry,
                    continuation: start.continuation,
                    journal_elapsed_seconds: start.elapsed_secs,
                    prepared_prompt_bytes: start.prepared_prompt_bytes,
                    observations: start.measurement.map(MeasurementRow::from),
                }
            }
        }
        #[derive(Serialize)]
        struct Row {
            workflow: Workflow,
            status: Status,
            elapsed_secs: Option<u64>,
            active: Option<Time>,
            inputs: Option<Inputs>,
            interventions: u64,
            approvals: u64,
            retries: u64,
            fixes: u64,
            checks_passed: u64,
            checks_failed: u64,
            independent_acceptance: Option<bool>,
            providers: Vec<ProviderRow>,
            ai_starts: Vec<StartRow>,
        }
        let runs = self
            .runs
            .iter()
            .map(|r| Row {
                workflow: r.workflow,
                status: r.status,
                elapsed_secs: r.elapsed_secs,
                active: r.work.active.map(|t| Time {
                    method: t.method,
                    seconds: t.seconds,
                }),
                inputs: r.inputs,
                interventions: r.interventions,
                approvals: r.approvals,
                retries: r.retries,
                fixes: r.fixes,
                checks_passed: r.checks_passed,
                checks_failed: r.checks_failed,
                independent_acceptance: r.accepted,
                providers: r.providers.iter().map(ProviderRow::from).collect(),
                ai_starts: r.starts.iter().map(StartRow::from).collect(),
            })
            .collect();
        serde_json::to_string_pretty(&Export {
            schema_version: 3,
            units: Units {
                time: "seconds",
                money: "millionths of USD",
                tokens: "tokens",
                counts: "events",
                bytes: "UTF-8 bytes",
                provider_duration: "milliseconds",
            },
            runs,
        })
        .map_err(|_| Error::Storage)
    }
}
