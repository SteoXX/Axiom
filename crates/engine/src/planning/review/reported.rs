//! A deterministic plan from a confirmed report. Nothing here starts a turn.
use super::*;
use crate::{
    defects::{Error as DefectError, Observation, Outcome, Probe, Receipt, Report, Source},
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
        let outcome =
            if !results.is_empty() && results.iter().all(|r| r.matches_failure(failure_line)) {
                Outcome::Confirmed
            } else {
                Outcome::NeedsEvidence
            };
        (outcome, Some(*report.clone()))
    }
}

impl Generation {
    pub fn repair_plan(
        project: &catalog::Project,
        observation: &Observation,
        write: String,
        settings: EffectiveSettings,
    ) -> Result<Self, DefectError> {
        let probe = &observation.probe;
        let repo = &probe.repository;
        let report = observation.report.as_ref().ok_or(DefectError::Denied)?;
        let regression = TestCommand::parse(&probe.command).map_err(|_| DefectError::Invalid)?;
        if observation.outcome != Outcome::Confirmed
            || observation.defect.is_none()
            || observation.repair.is_some()
            || observation.receipts.len() != 2
            || !report.valid()
            || project.id != probe.project
            || !project.repositories.contains(repo)
            || !repo.registration.checks.contains(&probe.command)
            || !repo
                .registration
                .checks
                .iter()
                .any(|c| TestCommand::parse(c).is_ok_and(|cmd| cmd != regression))
            || !settings
                .flags
                .get(&Flag::IndependentReview)
                .is_some_and(|f| f.value)
        {
            return Err(DefectError::Denied);
        }
        if write == "." || !area(&write) {
            return Err(DefectError::Invalid);
        }
        let scope = Scope {
            repository: repo.id,
            read: vec![".".into()],
            write: vec![write],
        };
        let request = Request {
            request: RequestId::new(),
            run: RunId::new(),
            brief: format!(
                "{} · {} @ {}",
                report.title, report.scenario, observation.base
            ),
            criteria: vec![report.expected.clone()],
            conventions:
                "Preserve the regression and suite. Change only the cause of the reported behavior."
                    .into(),
            repositories: vec![scope.clone()],
            impacts: BTreeSet::new(),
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
        let check = |command: &String| Check {
            criterion: NonZeroU16::MIN,
            repository: repo.id,
            command: command.clone(),
        };
        let worker = Task {
            id: "repair".to_owned().try_into().unwrap(),
            title: report.title.clone(),
            objective: format!(
                "{}\nSteps: {}\nEnvironment: {}\nObserved: {}\nImpact: {}",
                report.description,
                report.steps,
                report.environment,
                report.observed,
                report.impact
            ),
            dependencies: vec![],
            project: project.id,
            target: Target::Local,
            scopes: vec![scope.clone()],
            role: Role::Developer,
            capabilities: vec![Capability::Read, Capability::Write, Capability::Check],
            outputs: vec!["Minimal fix with unchanged regression assertions".into()],
            checks: vec![check(&probe.command)],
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
            checks: repo.registration.checks.iter().map(check).collect(),
        };
        generation.state = generation.assessed(
            format!("Two failures on {}. Verify the same assertion and the full suite before independent review.", observation.base),
            vec![worker, verifier],
            BTreeSet::new(),
        );
        let plan = generation
            .workspace
            .as_mut()
            .and_then(|w| w.plan.as_mut())
            .ok_or(DefectError::Invalid)?;
        plan.repair = Some(observation.operation);
        plan.disposition = Disposition::Awaiting;
        plan.endorsements.clear();
        plan.validate(&generation.input)
            .map_err(|_| DefectError::Invalid)?;
        // Avoid consuming the defect's only repair slot for a graph whose
        // frozen profiles or input cannot be used even before live preflight.
        generation
            .agent(Slot::Reviewer)
            .map_err(|_| DefectError::Denied)?;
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
