//! Classify only completed, independent checks. Neither a worker summary nor
//! the ordinal used by a wider check is evidence for a selected assertion.
use crate::{
    defects::{Assertion, Receipt, complete_output},
    implementation::Evidence,
    journeys,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FailedVerification {
    pub run: crate::ids::RunId,
    pub sequence: i64,
    pub operation: crate::ids::OperationId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Environment,
    Transient,
    Functional,
    Regression,
    Inconclusive,
    Build,
    Uncertain,
}

impl Failure {
    pub fn repairable(self) -> bool {
        matches!(self, Self::Functional | Self::Regression | Self::Build)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultKind {
    Passed,
    Failed(Failure),
    Unverified,
}

pub fn classify(
    evidence: &Evidence,
    assertion: Option<&Assertion>,
    scenario: Option<&str>,
    previously_passed: bool,
) -> ResultKind {
    use Failure::*;
    use ResultKind::*;
    let output = &evidence.output;
    if evidence.checkout_changed {
        return Failed(Uncertain);
    }
    let Some(exit) = evidence.exit else {
        return Failed(Uncertain);
    };
    let marker = journeys::has_marker(output);
    if exit == 0 && !marker && assertion.is_none_or(|a| a.accepts(output)) {
        return Passed;
    }
    if !complete_output(output) {
        return Failed(Inconclusive);
    }
    // A check can explicitly signal an environmental or temporary problem
    // using the conventional sysexits statuses. Unknown failures stay closed.
    if matches!(exit, 69 | 71 | 73 | 77 | 78 | 126 | 127)
        || [
            "No space left on device",
            "Permission denied",
            "command not found",
            "No such file or directory",
            "failed to download",
            "could not resolve host",
        ]
        .iter()
        .any(|s| output.contains(s))
    {
        return Failed(Environment);
    }
    let build_failure = output.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("error[E")
            || line.starts_with("error: could not compile ")
            || line.starts_with("test result: FAILED.")
            || line.starts_with("SyntaxError:")
            || line
                .strip_prefix("AXIOM_BUILD_FAILURE ")
                .is_some_and(|detail| !detail.trim().is_empty())
    });
    let failure_line_matches = matches!(assertion, Some(Assertion::FailureLine(line))
        if output.lines().any(|s| s == line));
    if exit == 75 {
        return Failed(
            if marker
                || failure_line_matches
                || build_failure
                || output
                    .lines()
                    .any(|line| line.trim_start().starts_with("AXIOM_BUILD_FAILURE"))
            {
                Inconclusive
            } else {
                Transient
            },
        );
    }
    let defect = if previously_passed {
        Regression
    } else {
        Functional
    };
    if marker {
        let receipt = Receipt {
            exit: Some(exit),
            duration_ms: evidence.duration_ms,
            output: output.clone(),
            changed: false,
        };
        return match journeys::failure(&receipt) {
            Some((_, report))
                if matches!(assertion, None | Some(Assertion::Journey))
                    && scenario.is_none_or(|s| s.eq_ignore_ascii_case(&report.scenario)) =>
            {
                Failed(defect)
            }
            _ => Failed(Inconclusive),
        };
    }
    if let Some(Assertion::Output(_)) = assertion
        && exit == 0
    {
        return Failed(defect);
    }
    if failure_line_matches && matches!(exit, 0 | 1) {
        return Failed(defect);
    }
    if exit != 0 && build_failure {
        return Failed(if previously_passed { Regression } else { Build });
    }
    Failed(if assertion.is_some() {
        Inconclusive
    } else {
        Uncertain
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Failure::*;
    use ResultKind::*;

    #[test]
    fn only_determinate_failures_can_ask_for_a_writer() {
        let mut e = Evidence {
            directory: Default::default(),
            checkout_changed: false,
            exit: Some(1),
            duration_ms: 1,
            output: String::new(),
        };
        for (code, text, failure) in [
            (75, "busy", Transient),
            (75, "AXIOM_BUILD_FAILURE lint", Inconclusive),
            (75, "error[E0425]: unknown variable", Inconclusive),
            (1, "AXIOM_BUILD_FAILURE lint", Build),
            (75, "AXIOM_JOURNEY {}", Inconclusive),
            (127, "command not found", Environment),
            (2, "unexpected control failure", Uncertain),
            (1, "AXIOM_JOURNEY {}", Inconclusive),
            (1, "error[E0425]: unknown variable", Build),
            (101, "test result: FAILED. 1 failed", Build),
            (1, "error[E0001]\n[…]\n", Inconclusive),
            (
                1,
                "Permission denied\nerror: could not compile foo",
                Environment,
            ),
        ] {
            e.exit = Some(code);
            e.output = text.into();
            assert_eq!(classify(&e, None, None, false), Failed(failure));
        }
        let line = Assertion::FailureLine("wrong fee".into());
        e.exit = Some(75);
        e.output = "wrong fee".into();
        assert_eq!(classify(&e, Some(&line), None, false), Failed(Inconclusive));
        e.exit = Some(1);
        assert_eq!(classify(&e, Some(&line), None, false), Failed(Functional));
        e.exit = Some(0);
        assert_eq!(classify(&e, Some(&line), None, false), Failed(Functional));
        assert_eq!(classify(&e, Some(&line), None, true), Failed(Regression));
        for (text, result) in [
            ("wrong fee\n[…]\n", Failed(Inconclusive)),
            ("wrong fee\nPermission denied", Failed(Environment)),
            ("wrong fee\nAXIOM_JOURNEY {}", Failed(Inconclusive)),
            ("wrong fee corrected", Passed),
        ] {
            e.output = text.into();
            assert_eq!(classify(&e, Some(&line), None, true), result);
        }
        e.output = "other".into();
        let wanted = Assertion::Output("ok".into());
        assert_eq!(classify(&e, Some(&wanted), None, false), Failed(Functional));
        assert_eq!(classify(&e, Some(&wanted), None, true), Failed(Regression));
        for code in [0, 1, 75] {
            e.exit = Some(code);
            e.output = "Permission denied".into();
            assert_eq!(
                classify(&e, Some(&wanted), None, false),
                Failed(Environment)
            );
        }
        e.checkout_changed = true;
        assert_eq!(classify(&e, None, None, false), Failed(Uncertain));
        e.checkout_changed = false;
        e.exit = None;
        assert_eq!(classify(&e, None, None, false), Failed(Uncertain));
    }
}
