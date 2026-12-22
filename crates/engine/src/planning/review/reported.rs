//! A deterministic plan from a confirmed report. Nothing here starts a turn.
use super::*;
use crate::{
    defects::{
        Assertion, Error as DefectError, Observation, Outcome, Probe, Receipt, Report, Source,
        output_value,
    },
    implementation::TestCommand,
    profiles::Slot,
    settings::Flag,
};

impl Probe {
    /// One match asks the journal for a fresh copy. Only a second match
    /// allows it to persist a confirmation.
    pub fn classify_report(&self, results: &[Receipt]) -> (Outcome, Option<Report>) {
        let Source::Reported {
            report,
            failure_line,
        } = &self.source
        else {
            return (Outcome::Inconclusive, None);
        };
        let outcome = if !results.is_empty()
            && results.iter().all(|r| {
                if failure_line.is_empty() {
                    r.complete()
                        && r.exit == Some(0)
                        && output_value(&r.output) == output_value(&report.observed)
                } else {
                    r.matches_failure(failure_line)
                }
            }) {
            Outcome::Confirmed
        } else {
            Outcome::NeedsEvidence
        };
        (outcome, Some(*report.clone()))
    }
}

// Protect the registered executable and explicit script/config inputs. Git
// read commands can name the product under test, e.g. git show HEAD:src/value.
fn touches_check(write: &str, check: &str) -> bool {
    let Ok(cmd) = TestCommand::parse(check) else {
        return true;
    };
    let write = write.to_lowercase();
    let overlaps = |text: &str| {
        let path = text.replace('\\', "/").to_lowercase();
        let mut parts = vec![];
        for part in path.split('/') {
            match part {
                "" | "." => (),
                ".." => {
                    parts.pop();
                }
                _ => parts.push(part),
            }
        }
        let path = parts.join("/");
        contains(&write, &path) || contains(&path, &write)
    };
    if overlaps(&cmd.program) {
        return true;
    }
    match (cmd.program.as_str(), cmd.args.first().map(String::as_str)) {
        ("git", Some("grep" | "show" | "ls-files")) => false,
        // A commit-bound Git comparison reads its reference from the object
        // store. A two-path comparison has no such distinction. Protect both.
        ("git", Some("diff"))
            if !cmd.args.iter().any(|s| s == "--no-index")
                && cmd
                    .args
                    .windows(2)
                    .any(|args| args[1] == "--" && CommitId::try_from(args[0].clone()).is_ok()) =>
        {
            false
        }
        _ => cmd.args.iter().any(|s| {
            overlaps(s)
                || s.strip_prefix('-')
                    .and_then(|option| option.split_once('='))
                    .is_some_and(|(_, path)| overlaps(path))
        }),
    }
}

impl Observation {
    fn confirmed(&self, automatic: bool) -> Result<&Report, DefectError> {
        let report = self.report.as_ref().ok_or(DefectError::Denied)?;
        let verified = match self.probe.source {
            Source::Reported { .. } => self.probe.classify_report(&self.receipts),
            Source::Journey => crate::journeys::classify(&self.probe, &self.receipts),
        };
        if !self.selectable()
            || self.receipts.len() != 2
            || !report.valid()
            || verified != (Outcome::Confirmed, Some(report.clone()))
            || (automatic && !self.automatic_severity())
        {
            return Err(DefectError::Denied);
        }
        Ok(report)
    }
}

impl RepairCriterion {
    fn label(&self) -> String {
        format!("{} · {}", self.report.scenario, self.report.expected)
    }
}

impl Plan {
    /// Check the association before composing a new worker request. A
    /// malformed selection must fail as a whole before reserving a turn.
    pub(crate) fn criteria_for_repair(
        &self,
        input: &Input,
        repository: &Repository,
    ) -> Result<Option<&[RepairCriterion]>, DefectError> {
        let criteria = match (
            self.repair_criteria_version,
            self.repair_criteria.as_deref(),
        ) {
            (None, None) => return Ok(None),
            (Some(RepairCriteriaVersion::V1), Some(criteria)) => criteria,
            _ => return Err(DefectError::Invalid),
        };
        let first = criteria.first().ok_or(DefectError::Invalid)?;
        if self.repair != Some(first.observation)
            || criteria.len() != input.criteria.len()
            || criteria.len() > crate::defects::Promotion::MAX
            || self.assertions.len() != criteria.len()
        {
            return Err(DefectError::Invalid);
        }
        let verifier = self
            .tasks
            .iter()
            .find(|task| task.role == Role::Verifier)
            .ok_or(DefectError::Invalid)?;
        if verifier
            .checks
            .iter()
            .any(|check| check.repository != repository.id)
            || verifier
                .checks
                .iter()
                .map(|check| &check.command)
                .ne(&repository.commands)
        {
            return Err(DefectError::Invalid);
        }
        let mut defects = BTreeSet::new();
        let mut observations = BTreeSet::new();
        let mut scenarios = BTreeSet::new();
        let mut commands = BTreeSet::new();
        for (index, row) in criteria.iter().enumerate() {
            if row.base != first.base
                || !row.report.valid()
                || row.label() != input.criteria[index]
                || !defects.insert(row.defect)
                || !observations.insert(row.observation)
                || !scenarios.insert(row.report.scenario.to_ascii_lowercase())
                || !commands.insert(&row.check.command)
                || usize::from(row.check.criterion.get()) != index + 1
                || row.check.repository != repository.id
                || verifier
                    .checks
                    .iter()
                    .filter(|check| *check == &row.check)
                    .count()
                    != 1
                || !self
                    .assertions
                    .get(&row.check.command)
                    .is_some_and(|assertion| match assertion {
                        Assertion::Output(expected) => expected == &row.report.expected,
                        Assertion::FailureLine(line) => {
                            super::valid_input(line) && !line.contains(['\n', '\r'])
                        }
                        Assertion::Journey => !row.report.evidence.trim().is_empty(),
                    })
            {
                return Err(DefectError::Invalid);
            }
        }
        Ok(Some(criteria))
    }
}

impl Generation {
    pub fn repair_plan(
        project: &catalog::Project,
        observations: &[Observation],
        write: String,
        settings: EffectiveSettings,
        automatic: bool,
        impact: crate::defects::Impact,
    ) -> Result<Self, DefectError> {
        use crate::settings::Limit;
        let observation = observations.first().ok_or(DefectError::Invalid)?;
        let probe = &observation.probe;
        let repo = &probe.repository;
        let mut selected = BTreeSet::new();
        let mut assertions = BTreeMap::new();
        let mut criteria = vec![];
        let mut commands = vec![];
        if project.id != probe.project
            || !project.repositories.contains(repo)
            || observations.len() > crate::defects::Promotion::MAX
            || !settings
                .flags
                .get(&Flag::IndependentReview)
                .is_some_and(|f| f.value)
            || (automatic
                && [Limit::Attempts, Limit::RepairCycles]
                    .iter()
                    .any(|k| settings.limits.get(k).is_none_or(|v| v.value == 0)))
        {
            return Err(DefectError::Denied);
        }
        for (index, row) in observations.iter().enumerate() {
            let report = row.confirmed(automatic)?;
            let cmd = &row.probe.command;
            let defect = row.defect.ok_or(DefectError::Denied)?;
            if row.probe.project != project.id
                || row.probe.repository != *repo
                || row.base != observation.base
                || !selected.insert(defect)
                || !repo.registration.checks.contains(cmd)
            {
                return Err(DefectError::Denied);
            }
            let parsed = TestCommand::parse(cmd).map_err(|_| DefectError::Invalid)?;
            if assertions.contains_key(cmd) {
                return Err(DefectError::Denied);
            }
            commands.push(parsed);
            let comparison = match &row.probe.source {
                Source::Reported { failure_line, .. } if failure_line.is_empty() => {
                    Assertion::Output(report.expected.clone())
                }
                Source::Reported { failure_line, .. } => {
                    Assertion::FailureLine(failure_line.clone())
                }
                Source::Journey => Assertion::Journey,
            };
            assertions.insert(cmd.clone(), comparison);
            criteria.push(RepairCriterion {
                defect,
                observation: row.operation,
                base: row.base.clone(),
                check: Check {
                    criterion: NonZeroU16::new((index + 1) as u16).unwrap(),
                    repository: repo.id,
                    command: cmd.clone(),
                },
                report: report.clone(),
            });
        }
        if !repo
            .registration
            .checks
            .iter()
            .any(|c| TestCommand::parse(c).is_ok_and(|cmd| !commands.contains(&cmd)))
        {
            return Err(DefectError::Denied);
        }
        let title = if let [criterion] = criteria.as_slice() {
            criterion.report.title.clone()
        } else {
            format!("Repair {} confirmed defects", criteria.len())
        };
        if write == "."
            || !area(&write)
            || repo
                .registration
                .checks
                .iter()
                .any(|cmd| touches_check(&write, cmd))
        {
            return Err(DefectError::Invalid);
        }
        let scope = Scope {
            repository: repo.id,
            read: vec![".".into()],
            write: vec![write],
        };
        use crate::defects::Impact as Declaration;
        let impacts = match impact {
            Declaration::Routine => BTreeSet::new(),
            Declaration::SharedContract => BTreeSet::from([Impact::SharedContract]),
            Declaration::ConsequentialData => BTreeSet::from([Impact::ConsequentialData]),
            Declaration::Uncertain if automatic => return Err(DefectError::Denied),
            Declaration::Uncertain | Declaration::Both => {
                BTreeSet::from([Impact::SharedContract, Impact::ConsequentialData])
            }
        };
        let request = Request {
            request: RequestId::new(),
            run: RunId::new(),
            brief: format!("{} @ {}", title, observation.base),
            criteria: criteria.iter().map(RepairCriterion::label).collect(),
            conventions:
                "Preserve the regression and suite. Change only the cause of the reported behavior."
                    .into(),
            repositories: vec![scope.clone()],
            impacts,
        };
        // Generation retains a planner preference for compatibility. No
        // planner session or usage is recorded for a fixed repair graph.
        let model = settings
            .profiles
            .as_ref()
            .and_then(|p| p.agents.get(&Slot::Planner))
            .and_then(|p| p.profile.definition.preferred)
            .unwrap_or(Model::SolMedium);
        let (input, workspace) =
            Workspace::prepare(project, request, settings).map_err(|_| DefectError::Denied)?;
        let mut generation = Generation {
            id: PlanId::new(),
            revision: Revision::FIRST,
            sequence: 1,
            input,
            t3_project: project.local_t3.ok_or(DefectError::Denied)?,
            model,
            protocol: Protocol::V3,
            workspace: Some(Box::new(workspace)),
            binding: None,
            state: State::Review,
        };
        let worker_check = criteria[0].check.clone();
        let worker = Task {
            id: "repair".to_owned().try_into().unwrap(),
            title,
            objective: "Address every selected defect. The writer probe checks only one of them."
                .into(),
            dependencies: vec![],
            project: project.id,
            target: Target::Local,
            scopes: vec![scope.clone()],
            role: Role::Developer,
            capabilities: vec![Capability::Read, Capability::Write, Capability::Check],
            outputs: vec!["Minimal fix with unchanged regression assertions".into()],
            checks: vec![worker_check.clone()],
        };
        let verifier = Task {
            id: "verify".to_owned().try_into().unwrap(),
            title: "Verify integrated repair".into(),
            objective: "Run the original regression and every registered check on the candidate."
                .into(),
            dependencies: vec![worker.id.clone()],
            project: project.id,
            target: Target::Local,
            scopes: vec![Scope {
                write: vec![],
                ..scope
            }],
            role: Role::Verifier,
            capabilities: vec![Capability::Read, Capability::Check],
            outputs: vec!["Check evidence for independent review".into()],
            checks: repo
                .registration
                .checks
                .iter()
                .map(|command| {
                    criteria
                        .iter()
                        .find(|row| row.check.command == *command)
                        .map_or_else(
                            || Check {
                                command: command.clone(),
                                ..worker_check.clone()
                            },
                            |row| row.check.clone(),
                        )
                })
                .collect(),
        };
        generation.state = generation.assessed(
            format!("Two failures on {}. Verify the same assertion and the full suite before independent review.", observation.base),
            vec![worker, verifier],
            BTreeSet::new(),
            false,
        );
        let plan = generation
            .workspace
            .as_mut()
            .and_then(|w| w.plan.as_mut())
            .ok_or(DefectError::Invalid)?;
        plan.repair = Some(observation.operation);
        plan.assertions = assertions;
        plan.repair_criteria_version = Some(RepairCriteriaVersion::V1);
        plan.repair_criteria = Some(criteria);
        if automatic {
            if plan.disposition != Disposition::Automatic {
                return Err(DefectError::Denied);
            }
        } else {
            plan.disposition = Disposition::Awaiting;
            plan.endorsements.clear();
        }
        plan.validate(&generation.input)
            .map_err(|_| DefectError::Invalid)?;
        // Avoid consuming the defect's only repair slot for a graph whose
        // frozen profiles or input cannot be used even before live preflight.
        for slot in [Slot::Reviewer, Slot::Worker] {
            let pin = generation.agent(slot).map_err(|_| DefectError::Denied)?;
            if automatic
                && pin.is_none_or(|p| {
                    p.profile.definition.billing != crate::profiles::Billing::Subscription
                        || p.profile.definition.budget == 0
                })
            {
                return Err(DefectError::Denied);
            }
        }
        let task = generation
            .plan()
            .and_then(|p| p.tasks.first())
            .ok_or(DefectError::Invalid)?;
        crate::execution::request(&generation, task).map_err(|error| match error {
            crate::feature::Error::Provider(_) => DefectError::Denied,
            _ => DefectError::Invalid,
        })?;
        Ok(generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repair_cannot_replace_the_registered_test() {
        for command in [
            "python3 tests/cart.py",
            "python3 './tests/cart.py'",
            "run --file=tmp/../tests/cart.py",
            "./tests/cart.py",
        ] {
            assert!(touches_check("tests", command));
            assert!(touches_check("Tests/cart.py", command));
            assert!(!touches_check("src/cart.py", command));
        }
        for command in [
            "git diff --no-index -- expected contract/version",
            "git diff --no-index -- contract/version expected",
        ] {
            assert!(touches_check("expected", command));
            assert!(touches_check("contract/version", command));
        }
        assert!(touches_check("tests", "python3 tests/test=cart.py"));
        assert!(touches_check("tests", "run --file=tests/test=cart.py"));
    }
}
