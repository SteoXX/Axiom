//! Desktop planning binds operator choices to catalog registrations and frozen
//! policy. Nothing in this module issues a worker or verification command.
use super::*;
use crate::{
    catalog,
    decisions::{Action as Gate, Outcome, Policy, Question, Resolution},
    implementation::CommitId,
    linked::EnvironmentId,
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

#[derive(Clone, Debug, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalBindingError {
    LinkedTarget,
    Mismatch,
}

impl Generation {
    /// Display only. Never infer a destination from another task's grant
    /// or from a catalog path.
    pub fn saved_environments(&self, task: &Task) -> BTreeSet<EnvironmentId> {
        if let Target::Linked(Some(id)) = task.target {
            return BTreeSet::from([id]);
        }
        self.input
            .repositories
            .iter()
            .filter_map(|grant| {
                let Target::Linked(Some(id)) = grant.target else {
                    return None;
                };
                (task.scopes.iter().any(|s| s.repository == grant.id)
                    || task.checks.iter().any(|c| c.repository == grant.id))
                .then_some(id)
            })
            .collect()
    }

    pub fn has_local_bindings(&self) -> bool {
        self.check_local_bindings().is_ok()
    }

    /// Recheck the route after loading a reviewed plan. A local registration
    /// alone cannot authorize a linked task, or vice versa.
    pub fn check_local_bindings(&self) -> Result<(), LocalBindingError> {
        use LocalBindingError::*;
        let (Some(workspace), Some(plan)) = (&self.workspace, self.plan()) else {
            return Err(Mismatch);
        };
        // An explicit linked destination takes priority over an identity
        // mismatch, even when both occurred in the same saved graph.
        if plan.tasks.iter().any(|t| t.target != Target::Local)
            || self
                .input
                .repositories
                .iter()
                .any(|r| r.target != Target::Local)
            || workspace
                .registrations
                .iter()
                .any(|r| !matches!(r.registration.target, catalog::Target::Local(_)))
        {
            return Err(LinkedTarget);
        }
        let mut local = BTreeSet::new();
        for r in &workspace.registrations {
            if !local.insert(r.id) {
                return Err(Mismatch);
            }
        }
        let mut granted = BTreeSet::new();
        for r in &self.input.repositories {
            if r.project != self.input.project || !granted.insert(r.id) {
                return Err(Mismatch);
            }
        }
        if local != granted
            || plan.tasks.iter().any(|task| {
                task.project != self.input.project
                    || task.scopes.is_empty()
                    || task.scopes.iter().any(|s| !local.contains(&s.repository))
                    || task.checks.iter().any(|c| !local.contains(&c.repository))
            })
        {
            return Err(Mismatch);
        }
        Ok(())
    }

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
            rationale,
            tasks,
            impacts,
            inferred_multiple: false,
            disposition: Disposition::Awaiting,
            endorsements: BTreeMap::new(),
        };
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
        if outcome == Outcome::Continue {
            plan.disposition = Disposition::Automatic;
            plan.endorse(self.revision);
        }
        workspace.plan = Some(plan);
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
        match edit {
            Edit::Replace(task) => {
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
                plan.endorse(self.revision);
                plan.disposition = Disposition::Approved;
            }
            Edit::Decline if plan.disposition != Disposition::Declined => {
                plan.endorsements.clear();
                plan.disposition = Disposition::Declined;
            }
            Edit::Ask(id, prompt) if plan.disposition != Disposition::Declined => {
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
