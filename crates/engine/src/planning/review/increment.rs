//! Compile only approved product work into the existing checked graph.
//! A copied roadmap cannot choose the repository, route, or launch budget.
use super::*;
use crate::{
    product::{Error as ProductError, Product, build::Phase},
    profiles::Slot,
};

impl Generation {
    pub fn increment(
        product: &Product,
        project: &catalog::Project,
        settings: EffectiveSettings,
    ) -> Result<Self, ProductError> {
        let build = product.execution()?;
        let proposal = product.proposal.as_ref().ok_or(ProductError::Invalid)?;
        if project.id != product.project
            || project.archived
            || build.phase != Phase::Ready
            || build.active.is_some()
            || !build.accepts(&settings)
            || product.brief.visual && product.reference().is_none()
        {
            return Err(ProductError::Denied);
        }
        let repository = build.repository.ok_or(ProductError::Stale)?;
        let registration = product.registration()?;
        if !project
            .repositories
            .iter()
            .any(|r| r.id == repository && r.registration == registration)
        {
            return Err(ProductError::Stale);
        }
        let batch = product.batch()?;
        let mut tasks = Vec::new();
        let mut criteria = Vec::new();
        let mut checks = Vec::new();
        let mut writes = BTreeSet::new();
        let mut tested = BTreeSet::new();
        for increment in &batch {
            let id = TaskId::try_from(increment.id.clone()).map_err(|_| ProductError::Invalid)?;
            let mut writer_checks = vec![];
            for criterion in &increment.criteria {
                criteria.push(criterion.clone());
                let index = u16::try_from(criteria.len()).map_err(|_| ProductError::Invalid)?;
                writer_checks.push(Check {
                    criterion: NonZeroU16::new(index).ok_or(ProductError::Invalid)?,
                    repository,
                    command: increment.checks[0].clone(),
                });
            }
            tested.insert(increment.checks[0].clone());
            for command in &increment.checks[1..] {
                if tested.insert(command.clone()) {
                    checks.push(Check {
                        command: command.clone(),
                        ..writer_checks[0].clone()
                    });
                }
            }
            writes.extend(increment.scope.iter().cloned());
            let mut read = if batch.len() == 1 {
                vec![".".into()]
            } else {
                increment.scope.clone()
            };
            if batch.len() > 1 && !read.iter().any(|s| s == "AGENTS.md") {
                read.push("AGENTS.md".into());
            }
            tasks.push(Task {
                id,
                title: increment.title.clone(),
                objective: increment.objective.clone(),
                dependencies: vec![],
                project: project.id,
                target: Target::Local,
                scopes: vec![Scope {
                    repository,
                    read,
                    write: increment.scope.clone(),
                }],
                role: Role::Developer,
                capabilities: vec![Capability::Read, Capability::Write, Capability::Check],
                outputs: vec![format!(
                    "Runnable increment and tests. Check with {}",
                    increment.checks.join(", ")
                )],
                checks: writer_checks,
            });
        }
        // Keep earlier regression commands in the final suite. One writer
        // already verifies its own primary command on a detached copy.
        for command in build.checkpoints.iter().flat_map(|c| &c.checks) {
            if tested.insert(command.clone()) {
                checks.push(Check {
                    criterion: NonZeroU16::MIN,
                    repository,
                    command: command.clone(),
                });
            }
        }
        if tasks.len() > 1 || !checks.is_empty() {
            if tasks.len() > 1 {
                checks.extend(tasks.iter().map(|t| t.checks[0].clone()));
            }
            let mut id = "verify".to_string();
            while batch.iter().any(|i| i.id == id) {
                id.push('_')
            }
            tasks.push(Task {
                id: id.try_into().map_err(|_| ProductError::Invalid)?,
                title: "Verify integrated increments".into(),
                objective: "Exercise the approved checks on the combined revision.".into(),
                dependencies: tasks.iter().map(|t| t.id.clone()).collect(),
                project: project.id,
                target: Target::Local,
                scopes: vec![Scope {
                    repository,
                    read: vec![".".into()],
                    write: vec![],
                }],
                role: Role::Verifier,
                capabilities: vec![Capability::Read, Capability::Check],
                outputs: vec!["Integrated check receipts".into()],
                checks,
            });
        }
        let conventions = format!(
            "Implement only the current increment. Preserve earlier behavior and AGENTS.md. Axiom packages tracked files. {}\n{}\n{}",
            proposal.architecture,
            proposal.stack,
            product.reference().unwrap_or_default()
        );
        let request = Request {
            request: RequestId::new(),
            run: RunId::new(),
            brief: format!(
                "{}\nCurrent milestone: {}. Assess only this increment's criteria, not future work.",
                proposal.specification, batch[0].milestone
            ),
            criteria,
            conventions,
            repositories: vec![Scope {
                repository,
                read: vec![".".into()],
                write: writes.into_iter().collect(),
            }],
            impacts: BTreeSet::from([Impact::NewProduct]),
        };
        let model = settings
            .profiles
            .as_ref()
            .and_then(|p| p.agents.get(&Slot::Planner))
            .and_then(|p| p.profile.definition.preferred)
            .unwrap_or(Model::SolMedium);
        let (input, workspace) =
            Workspace::prepare(project, request, settings).map_err(|_| ProductError::Invalid)?;
        let mut generation = Generation {
            id: PlanId::new(),
            revision: Revision::FIRST,
            sequence: 1,
            input,
            t3_project: project.local_t3.ok_or(ProductError::Denied)?,
            model,
            protocol: Protocol::V3,
            workspace: Some(Box::new(workspace)),
            binding: None,
            state: State::Review,
        };
        generation.state = generation.assessed(
            format!(
                "Approved product revision {}. Verify before advancing.",
                product.sequence
            ),
            tasks,
            BTreeSet::new(),
        );
        let plan = generation
            .workspace
            .as_mut()
            .and_then(|w| w.plan.as_mut())
            .ok_or(ProductError::Invalid)?;
        plan.disposition = Disposition::Approved;
        plan.endorse(Revision::FIRST);
        plan.validate(&generation.input)
            .map_err(|_| ProductError::Invalid)?;
        for slot in [Slot::Reviewer, Slot::Worker] {
            generation
                .agent(slot)
                .map_err(|_| ProductError::Denied)?
                .ok_or(ProductError::Denied)?;
        }
        for task in &generation.plan().ok_or(ProductError::Invalid)?.tasks {
            if crate::execution::writer(task).is_some() {
                crate::execution::request(&generation, task).map_err(|_| ProductError::Invalid)?;
            }
        }
        Ok(generation)
    }
}
