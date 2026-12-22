//! A trusted journey owns its synthetic inputs and assertions. The engine
//! accepts exactly one structured discrepancy per failing invocation.
use crate::defects::{Outcome, Probe, Receipt, Report, Source};

const MARKER: &str = "AXIOM_JOURNEY";

fn markers(receipt: &Receipt) -> impl Iterator<Item = &str> {
    receipt
        .output
        .lines()
        .filter(|s| s.trim_start().starts_with(MARKER))
}

pub(crate) fn has_marker(output: &str) -> bool {
    output
        .lines()
        .any(|line| line.trim_start().starts_with(MARKER))
}

/// The exact line is the regression signature, including synthetic evidence.
pub fn failure(receipt: &Receipt) -> Option<(&str, Report)> {
    if receipt.exit != Some(1) || !receipt.complete() {
        return None;
    }
    let mut lines = markers(receipt);
    let line = lines.next()?;
    let json = line.strip_prefix(MARKER)?.strip_prefix(' ')?;
    let report: Report = serde_json::from_str(json).ok()?;
    (lines.next().is_none() && report.valid() && !report.evidence.trim().is_empty())
        .then_some((line, report))
}

/// On the first receipt, Confirmed requests a fresh copy from the journal.
/// Only the journal can commit the final outcome, after the second receipt.
pub fn classify(probe: &Probe, receipts: &[Receipt]) -> (Outcome, Option<Report>) {
    if !matches!(probe.source, Source::Journey) {
        return (Outcome::Inconclusive, None);
    }
    match receipts {
        [one] if one.exit == Some(0) && one.complete() && !has_marker(&one.output) => {
            (Outcome::Passed, None)
        }
        [one] | [one, _] => {
            let Some((line, report)) = failure(one) else {
                return (Outcome::Inconclusive, None);
            };
            let outcome = if receipts
                .get(1)
                .is_none_or(|next| failure(next).is_some_and(|(other, _)| line == other))
            {
                Outcome::Confirmed
            } else {
                Outcome::Inconclusive
            };
            (outcome, Some(report))
        }
        _ => (Outcome::Inconclusive, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{Registration, Repository, Target},
        clarification::ProjectId,
        ids::RepositoryId,
    };
    const LINE: &str = r#"AXIOM_JOURNEY {"scenario":"draft.date","title":"Wrong day","description":"Draft shifts on reload","severity":"High","impact":"Wrong invoice date","steps":"Save and reopen","expected":"Monday","observed":"Sunday","environment":"UTC-8","evidence":"2026-03-01"}"#;

    fn classify_as_journey(results: &[Receipt]) -> Outcome {
        let probe = Probe {
            project: ProjectId::parse("00000000-0000-4000-8000-000000000001").unwrap(),
            repository: Repository {
                id: RepositoryId::new(),
                registration: Registration {
                    profile: None,
                    target: Target::Local("project".into()),
                    base: "main".into(),
                    checks: vec!["check".into()],
                },
            },
            command: "check".into(),
            source: Source::Journey,
        };
        classify(&probe, results).0
    }

    fn result(exit: i32, output: &str) -> Receipt {
        Receipt {
            exit: Some(exit),
            output: output.into(),
            duration_ms: 10,
            changed: false,
        }
    }

    #[test]
    fn only_a_unique_complete_failure_can_request_confirmation() {
        let first = result(1, LINE);
        assert_eq!(
            classify_as_journey(&[first.clone(), result(1, &format!("log\r\n{LINE}\r\n"))]),
            Outcome::Confirmed
        );
        let pass = result(0, "OK");
        assert_eq!(
            classify_as_journey(std::slice::from_ref(&pass)),
            Outcome::Passed
        );
        assert_eq!(
            classify_as_journey(&[first.clone(), pass]),
            Outcome::Inconclusive
        );
        assert_eq!(
            classify_as_journey(&[first.clone(), result(1, &LINE.replace("Sunday", "Friday"))]),
            Outcome::Inconclusive
        );
        for bad in [
            result(1, "assertion failed"),
            result(1, "AXIOM_JOURNEY {"),
            result(1, &format!("{LINE}\n{LINE}")),
            result(1, &format!("{LINE}\n AXIOM_JOURNEY ???")),
            result(1, &LINE.replace("2026-03-01", " ")),
            result(1, &LINE.replace("Sunday", "Monday")),
            result(1, &LINE.replace("High", "Suggestion")),
            result(1, &format!("{LINE}\n[…]\n")),
            result(0, LINE),
            result(0, "AXIOM_JOURNEY"),
            result(2, LINE),
            Receipt {
                changed: true,
                ..first.clone()
            },
            Receipt {
                exit: None,
                ..first.clone()
            },
        ] {
            assert_eq!(
                classify_as_journey(std::slice::from_ref(&bad)),
                Outcome::Inconclusive
            );
            assert_eq!(
                classify_as_journey(&[first.clone(), bad]),
                Outcome::Inconclusive
            );
        }
    }
}
