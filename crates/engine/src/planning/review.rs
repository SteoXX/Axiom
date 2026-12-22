//! Desktop planning binds operator choices to catalog registrations and frozen
//! policy. Nothing in this module issues a worker or verification command.
mod increment;
mod reported;
mod verification;
use super::*;
use crate::{
    catalog,
    decisions::{Action as Gate, Outcome, Policy, Question, Resolution},
    implementation::CommitId,
    settings::EffectiveSettings,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Impact {
    NewProduct,
    MultipleRepositories,
    SharedContract,
    ConsequentialData,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Request {
    pub request: RequestId,
    pub run: RunId,
    pub brief: String,
    pub criteria: Vec<String>,
    pub conventions: String,
    pub repositories: Vec<Scope>,
    pub impacts: BTreeSet<Impact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub registrations: Vec<catalog::Repository>,
    pub settings: EffectiveSettings,
    pub declared: BTreeSet<Impact>,
    pub answers: Vec<Resolution>,
    pub plan: Option<Plan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Disposition {
    Awaiting,
    Automatic,
    Approved,
    Declined,
}

/// The review survives edits to unrelated branches only. Planning produces
/// no check evidence itself. A future verifier must still check the head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endorsement {
    pub revision: Revision,
    pub verified_head: Option<CommitId>,
}

/// The confirmed observation behind one acceptance criterion. Its ordinal
/// binds the check to the existing plan and independent review protocol.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairCriterion {
    pub defect: crate::ids::DefectId,
    pub observation: crate::ids::OperationId,
    pub base: CommitId,
    pub check: Check,
    pub report: crate::defects::Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum RepairCriteriaVersion {
    V1,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// A fixed repair has no planner turn. Its checks and scope cannot be edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<crate::ids::OperationId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assertions: BTreeMap<String, crate::defects::Assertion>,
    // Retain a separate marker so a missing selection cannot make a new plan
    // look like a legacy plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repair_criteria_version: Option<RepairCriteriaVersion>,
    // Older runs have no structured selection. Preserve their original prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair_criteria: Option<Vec<RepairCriterion>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    controls: BTreeSet<TaskId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    setup: BTreeMap<TaskId, Vec<Check>>,
    pub rationale: String,
    pub tasks: Vec<Task>,
    pub impacts: BTreeSet<Impact>,
    // Distinguish derived impact from a deliberately reported one when
    // a later proposal no longer needs a second repository.
    #[serde(default)]
    inferred_multiple: bool,
    pub disposition: Disposition,
    pub endorsements: BTreeMap<TaskId, Endorsement>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Edit {
    Replace(Task),
    Approve,
    Decline,
    Ask(TaskId, Question),
}

impl Revision {
    fn next(self) -> Result<Self, Error> {
        self.0.checked_add(1).map(Self).ok_or(Error::Stale)
    }
}

impl Workspace {
    fn prepare(
        project: &catalog::Project,
        request: Request,
        settings: EffectiveSettings,
    ) -> Result<(Input, Self), Error> {
        if !super::valid_input(&request.conventions) {
            return Err(Error::Invalid(Invalid::Input));
        }
        if project.archived || project.local_t3.is_none() {
            return Err(Error::Stale);
        }
        let mut registrations = Vec::new();
        let mut repositories = Vec::new();
        for Scope {
            repository: id,
            read,
            write,
        } in request.repositories
        {
            let repo = project
                .repositories
                .iter()
                .find(|r| r.id == id)
                .ok_or(Error::Invalid(Invalid::Repository(id)))?;
            let catalog::Target::Local(path) = &repo.registration.target else {
                return Err(Error::Invalid(Invalid::UnsupportedTarget));
            };
            repo.registration
                .validate()
                .map_err(|_| Error::Invalid(Invalid::Repository(id)))?;
            let mut capabilities = vec![Capability::Read, Capability::Check];
            if !write.is_empty() {
                capabilities.push(Capability::Write);
            }
            registrations.push(repo.clone());
            repositories.push(Repository {
                id,
                project: project.id,
                target: Target::Local,
                conventions: format!(
                    "{} · {}",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    request.conventions
                ),
                read,
                write,
                capabilities,
                commands: repo.registration.checks.clone(),
            });
        }
        let input = Input {
            project: project.id,
            request: request.request,
            run: request.run,
            brief: request.brief,
            criteria: request.criteria,
            repositories,
            single_task: false,
        };
        input.validate().map_err(Error::Invalid)?;
        Ok((
            input,
            Self {
                registrations,
                settings,
                declared: request.impacts,
                answers: vec![],
                plan: None,
            },
        ))
    }

    pub fn matches(&self, repositories: &[catalog::Repository]) -> bool {
        !self.registrations.is_empty()
            && self.registrations.iter().all(|r| repositories.contains(r))
    }
}

impl Plan {
    fn assess_repositories(&mut self) {
        if self.inferred_multiple {
            self.impacts.remove(&Impact::MultipleRepositories);
        }
        let mut used = self
            .tasks
            .iter()
            .flat_map(|t| &t.scopes)
            .map(|s| s.repository);
        let first = used.next();
        self.inferred_multiple =
            used.any(|id| Some(id) != first) && self.impacts.insert(Impact::MultipleRepositories);
    }

    fn endorse(&mut self, revision: Revision) {
        for task in &self.tasks {
            self.endorsements
                .entry(task.id.clone())
                .or_insert(Endorsement {
                    revision,
                    verified_head: None,
                });
        }
    }

    pub(crate) fn validate(&self, input: &Input) -> Result<(), Error> {
        if self.repair_criteria_version.is_some() || self.repair_criteria.is_some() {
            let [repository] = input.repositories.as_slice() else {
                return Err(Error::Invalid(Invalid::Input));
            };
            self.criteria_for_repair(input, repository)
                .map_err(|_| Error::Invalid(Invalid::Input))?;
        }
        if !self.controls.is_empty() || !self.setup.is_empty() {
            let covered: BTreeSet<_> = self
                .tasks
                .iter()
                .flat_map(|t| {
                    t.checks
                        .iter()
                        .filter(|c| !self.independent_control(&t.id, c))
                        .map(|c| c.criterion.get())
                })
                .collect();
            for index in 1..=input.criteria.len() as u16 {
                if !covered.contains(&index) {
                    return Err(Error::Invalid(Invalid::UncoveredCriterion(index)));
                }
            }
        }
        Proposal::Plan {
            rationale: self.rationale.clone(),
            tasks: self.tasks.clone(),
        }
        .validate(input)
        .map_err(Error::Invalid)
    }

    fn invalidate(&mut self, changed: &TaskId) {
        let mut affected = BTreeSet::from([changed.clone()]);
        loop {
            let before = affected.len();
            for task in &self.tasks {
                if task.dependencies.iter().any(|id| affected.contains(id)) {
                    affected.insert(task.id.clone());
                }
            }
            if before == affected.len() {
                break;
            }
        }
        self.endorsements.retain(|id, _| !affected.contains(id));
        self.disposition = Disposition::Awaiting;
    }
}

impl Generation {
    /// Read-side disclosure only. Appends also check these registrations
    /// inside the transaction that records the decision or launch.
    pub fn current_grants(&self, catalog: &catalog::Catalog) -> bool {
        catalog.project(self.input.project).is_some_and(|p| {
            !p.archived
                && p.local_t3 == Some(self.t3_project)
                && self
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.matches(&p.repositories))
        })
    }

    pub fn plan(&self) -> Option<&Plan> {
        self.workspace.as_ref()?.plan.as_ref()
    }

    pub(super) fn assessed(
        &mut self,
        rationale: String,
        tasks: Vec<Task>,
        mut impacts: BTreeSet<Impact>,
        from_planner: bool,
    ) -> State {
        let Some(workspace) = &mut self.workspace else {
            return State::NonExecutable { rationale, tasks };
        };
        impacts.extend(&workspace.declared);
        // Preserve operator and model disclosures. Infer repository count
        // from the validated graph, including read-only scopes.
        if let Some(previous) = &workspace.plan {
            impacts.extend(
                previous
                    .impacts
                    .iter()
                    .copied()
                    .filter(|i| !previous.inferred_multiple || *i != Impact::MultipleRepositories),
            );
        }
        let mut plan = Plan {
            controls: BTreeSet::new(),
            setup: BTreeMap::new(),
            repair: None,
            assertions: BTreeMap::new(),
            repair_criteria: None,
            repair_criteria_version: None,
            rationale,
            tasks,
            impacts,
            inferred_multiple: false,
            disposition: Disposition::Awaiting,
            endorsements: BTreeMap::new(),
        };
        // Fixed repairs and approved product increments have their own
        // immutable graphs. Only augment a validated planning response.
        if from_planner && let Err(error) = plan.include_profiles(workspace, &self.input) {
            return State::Invalid(error);
        }
        plan.assess_repositories();
        let outcome = Policy {
            settings: &workspace.settings,
            permitted: true,
            paid_usage_allowed_or_unused: true,
            within_limits: true,
            material_ambiguity: false,
        }
        .evaluate(Gate::Plan {
            complex: !plan.impacts.is_empty(),
            require_confirmation: workspace.plan.is_some(),
        });
        // Preserve only identical tasks with unchanged prerequisite trees.
        // The asked branch was already invalidated when its question opened.
        if let Some(previous) = &workspace.plan {
            plan.endorsements = previous.endorsements.clone();
            for before in &previous.tasks {
                if !plan.tasks.contains(before) {
                    plan.invalidate(&before.id);
                }
            }
        }
        workspace.plan = Some(plan);
        if outcome == Outcome::Continue
            && crate::execution::check_worker_inputs(self).is_ok()
            && let Some(plan) = self.workspace.as_mut().and_then(|w| w.plan.as_mut())
        {
            plan.disposition = Disposition::Automatic;
            plan.endorse(self.revision);
        }
        State::Review
    }

    fn edited(&self, edit: Edit) -> Result<Self, Error> {
        if self.state != State::Review {
            return Err(Error::Stale);
        }
        let mut next = self.clone();
        let plan = next
            .workspace
            .as_mut()
            .and_then(|w| w.plan.as_mut())
            .ok_or(Error::Stale)?;
        plan.validate(&self.input)?;
        if plan.repair.is_some() && !matches!(edit, Edit::Approve | Edit::Decline) {
            return Err(Error::Stale);
        }
        match edit {
            Edit::Replace(task) => {
                if plan.supplemental(&task.id) || plan.has_setup(&task.id) {
                    return Err(Error::Stale);
                }
                let current = plan
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == task.id)
                    .ok_or(Error::Stale)?;
                if current == &task {
                    return Err(Error::Stale);
                }
                *current = task.clone();
                plan.validate(&self.input)?;
                plan.assess_repositories();
                plan.invalidate(&task.id);
                next.revision = self.revision.next()?;
            }
            Edit::Approve if plan.disposition == Disposition::Awaiting => {
                crate::execution::check_worker_inputs(self).map_err(Error::Invalid)?;
                plan.endorse(self.revision);
                plan.disposition = Disposition::Approved;
            }
            Edit::Decline if plan.disposition != Disposition::Declined => {
                plan.endorsements.clear();
                plan.disposition = Disposition::Declined;
            }
            Edit::Ask(id, prompt)
                if plan.disposition != Disposition::Declined
                    && !plan.supplemental(&id)
                    && !plan.has_setup(&id) =>
            {
                let affected = plan
                    .tasks
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or(Error::Stale)?
                    .clone();
                if !prompt.valid() {
                    return Err(Error::Invalid(Invalid::InvalidChoices));
                }
                plan.invalidate(&id);
                next.state = State::TaskQuestion {
                    affected: Box::new(affected),
                    head: None,
                    prompt,
                };
            }
            _ => return Err(Error::Stale),
        }
        next.sequence = self.sequence.checked_add(1).ok_or(Error::Stale)?;
        Ok(next)
    }
}

pub async fn edit(
    journal: &impl Journal,
    expected: &Generation,
    change: Edit,
) -> Result<Generation, Error> {
    if journal.generation(expected.input.run).await?.as_ref() != Some(expected) {
        return Err(Error::Stale);
    }
    let next = expected.edited(change)?;
    journal.append(&next).await?;
    Ok(next)
}

impl<J: Journal, P: PlanningThreads> Planner<J, P> {
    pub async fn request(
        &self,
        project: &catalog::Project,
        request: Request,
        model: Model,
        settings: EffectiveSettings,
    ) -> Result<Generation, Error> {
        let (input, workspace) = Workspace::prepare(project, request, settings)?;
        self.begin(
            input,
            project.local_t3.ok_or(Error::Stale)?,
            model,
            Some(workspace),
        )
        .await
    }

    /// A new, explicitly requested planning operation, never a retry. The
    /// previous operation and its exact answer remain in the journal.
    pub async fn continue_after_answer(&self, expected: &Generation) -> Result<Generation, Error> {
        let mut next = self
            .journal
            .generation(expected.input.run)
            .await?
            .ok_or(Error::Stale)?;
        if &next != expected {
            return Err(Error::Stale);
        }
        let State::Clarified(resolution) = next.state else {
            return Err(Error::Stale);
        };
        let workspace = next.workspace.as_mut().ok_or(Error::Stale)?;
        workspace.answers.push(*resolution);
        next.sequence = next.sequence.checked_add(1).ok_or(Error::Stale)?;
        next.revision = next.revision.next()?;
        next.binding = None;
        next.state = State::Launching;
        self.launch(next).await
    }
}

impl<J: Journal, P: PlanningThreads> Planner<J, P> {
    /// A product has no checkout and grants no scopes. Keep the ordinary
    /// planner's one-turn reservation, profile snapshot and recovery path.
    pub async fn product(
        &self,
        draft: &crate::product::Product,
        t3_project: ProjectId,
        model: Model,
        settings: EffectiveSettings,
    ) -> Result<Generation, Error> {
        use crate::product::Field;
        let run = draft.planning.ok_or(Error::Stale)?;
        let mut criteria = vec![format!("Visual interface = {}", draft.brief.visual)];
        for field in Field::ALL {
            let value = draft.brief.get(field);
            if field != Field::Idea && !value.is_empty() {
                criteria.push(format!("{field:?} = {value}"));
            }
        }
        for (question, answer) in &draft.answers {
            criteria.push(format!("Decision [{question}] = {answer}"));
        }
        if !draft.rejection.is_empty() {
            criteria.push(format!("Requested revision = {}", draft.rejection));
        }
        if let Some(proposal) = &draft.proposal {
            for increment in &proposal.increments {
                criteria.push(format!(
                    "Previously proposed {} = {}",
                    increment.id, increment.objective
                ));
            }
        }
        let brief = draft.brief.get(Field::Idea).to_owned();
        if !valid_input(&brief) || self.journal.generation(run).await?.is_some() {
            return Err(Error::Stale);
        }
        self.launch(Generation {
            id: PlanId::new(),
            revision: Revision::FIRST,
            sequence: 1,
            input: Input {
                project: draft.project,
                request: RequestId::new(),
                run,
                brief,
                criteria,
                repositories: vec![],
                single_task: false,
            },
            t3_project,
            model,
            protocol: Protocol::Product,
            workspace: Some(Box::new(Workspace {
                registrations: vec![],
                settings,
                declared: BTreeSet::from([Impact::NewProduct]),
                answers: vec![],
                plan: None,
            })),
            binding: None,
            state: State::Launching,
        })
        .await
    }
}
