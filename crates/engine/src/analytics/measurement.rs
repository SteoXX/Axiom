//! Optional turn-scoped observations. A thread lifetime total, a provider price
//! or a token estimate cannot substitute for a receipt for this exact turn.
use crate::planning::Model;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Measurement {
    /// True only after matching the user message returned for this turn.
    pub echoed: bool,
    pub prompt_bytes: Option<u64>,
    pub response_bytes: Option<u64>,
    pub duration_ms: Option<u64>,
    /// Turn token counters. Cached input and reasoning are included subsets.
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
    pub tool_calls: Option<u64>,
    /// The pair read back from configuration. Execution can differ.
    pub observed: Option<Model>,
    pub executed: Option<Model>,
    pub simulated: bool,
}

impl Measurement {
    pub fn prompt(text: &str, simulated: bool) -> Self {
        Self {
            simulated,
            prompt_bytes: Some(text.len() as u64),
            ..Self::default()
        }
    }

    pub fn uncached(self) -> Option<u64> {
        self.input?.checked_sub(self.cached?)
    }

    pub fn tokens(self) -> Option<u64> {
        self.input?.checked_add(self.output?)
    }

    /// Enrich only after checking the original binding. For an accumulating
    /// turn counter, repeated and out-of-order observations are high-water marks.
    /// No grant, launch or charge follows from a measurement.
    pub fn enrich(current: &mut Option<Self>, next: Option<Self>) {
        let Some(next) = next else { return };
        let Some(old) = current else {
            *current = Some(next);
            return;
        };
        if old.simulated != next.simulated {
            return;
        }
        old.echoed |= next.echoed;
        old.prompt_bytes = old.prompt_bytes.or(next.prompt_bytes);
        old.response_bytes = old.response_bytes.or(next.response_bytes);
        old.observed = old.observed.or(next.observed);
        old.executed = old.executed.or(next.executed);
        old.duration_ms = old.duration_ms.max(next.duration_ms);
        old.input = old.input.max(next.input);
        old.cached = old.cached.max(next.cached);
        old.output = old.output.max(next.output);
        old.reasoning = old.reasoning.max(next.reasoning);
        old.tool_calls = old.tool_calls.max(next.tool_calls);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simulated_preparations_cannot_change_source_on_restart() {
        for simulated in [true, false] {
            let prepared = Some(Measurement::prompt("ok", simulated));
            let mut observed = prepared;
            Measurement::enrich(
                &mut observed,
                Some(Measurement {
                    echoed: true,
                    simulated: !simulated,
                    ..Default::default()
                }),
            );
            assert_eq!(observed, prepared);
        }
    }

    #[test]
    fn partial_cumulative_and_duplicate_receipts_never_add_subsets() {
        let first = Measurement {
            input: Some(23),
            cached: Some(20),
            ..Measurement::prompt("è", false)
        };
        let mut current = Some(first);
        assert_eq!(first.tokens(), None);
        let last = Measurement {
            input: Some(27),
            output: Some(9),
            reasoning: Some(3),
            tool_calls: Some(0),
            ..Default::default()
        };
        for receipt in [
            last,
            last,
            first,
            Measurement {
                input: Some(99),
                simulated: true,
                ..last
            },
        ] {
            Measurement::enrich(&mut current, Some(receipt));
        }
        let m = current.unwrap();
        assert_eq!(
            (m.prompt_bytes, m.response_bytes, m.tool_calls),
            (Some(2), None, Some(0))
        );
        assert_eq!((m.tokens(), m.uncached()), (Some(36), Some(7)));
        assert_eq!(
            Measurement {
                input: Some(1),
                ..m
            }
            .uncached(),
            None
        );
        assert_eq!(
            Measurement {
                input: Some(u64::MAX),
                ..m
            }
            .tokens(),
            None
        );
    }
}
