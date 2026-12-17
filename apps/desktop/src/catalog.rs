use crate::{
    canvas::WorkspaceView,
    history::{Page, ProjectPage},
    messages::Language,
    profile_path,
    workspace::Focus,
};
use axiom_engine::{
    catalog::{Active, Catalog, Change, Error, Project, Registration, Repository, Target, Work},
    clarification::{self, ProjectId},
    ids::{RepositoryId, RunId},
    planning::Journal,
};
use axiom_infrastructure::catalog::{CheckoutIssue, checkout_status};
use dioxus::prelude::*;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) data: Catalog,
    page: Option<Page>,
    pub busy: bool,
    pub(crate) error: Option<Error>,
    draft: Draft,
    generation: u64,
    inspection: u64,
    confirming: bool,
}

#[derive(Default)]
struct Draft {
    project: Option<ProjectId>,
    repository: Option<RepositoryId>,
    registering: bool,
    name: String,
    t3: String,
    linked: bool,
    location: String,
    base: String,
    checks: String,
}

pub(crate) fn location(target: &Target) -> String {
    match target {
        Target::Local(root) => root.display().to_string(),
        Target::T3(reference) => reference.clone(),
    }
}

impl Draft {
    fn project(project: &Project) -> Self {
        Self {
            project: Some(project.id),
            name: project.name.clone(),
            t3: project.local_t3.map(|t| t.to_string()).unwrap_or_default(),
            ..Self::default()
        }
    }

    fn repository(project: ProjectId, repo: Option<&Repository>) -> Self {
        let mut draft = Self {
            project: Some(project),
            registering: true,
            base: "main".into(),
            ..Self::default()
        };
        if let Some(repo) = repo {
            let reg = &repo.registration;
            draft.repository = Some(repo.id);
            draft.linked = matches!(reg.target, Target::T3(_));
            draft.location = location(&reg.target);
            draft.base.clone_from(&reg.base);
            draft.checks = reg.checks.join("\n");
        }
        draft
    }

    fn save(&self) -> Result<Change, Error> {
        if self.registering {
            let project = self.project.ok_or(Error::Stale)?;
            let reg = Registration {
                target: if self.linked {
                    Target::T3(self.location.clone())
                } else {
                    Target::Local(self.location.clone().into())
                },
                base: self.base.clone(),
                checks: self.checks.lines().map(String::from).collect(),
            };
            return Ok(match self.repository {
                Some(id) => Change::Update(project, id, reg),
                None => Change::Attach(project, reg),
            });
        }
        let name = self.name.trim().to_owned();
        let t3 = if self.t3.trim().is_empty() {
            None
        } else {
            Some(ProjectId::parse(&self.t3).map_err(|_| Error::Reference)?)
        };
        Ok(match self.project {
            Some(id) => Change::Edit(id, name, t3),
            None => Change::Create(name, t3),
        })
    }
}

impl State {
    pub(crate) fn current(&self) -> Option<&Project> {
        self.draft.project.and_then(|id| self.data.project(id))
    }

    pub(crate) fn choose(&mut self, id: ProjectId) {
        if !self.busy && !self.needs_refresh() && self.data.project(id).is_some() {
            self.select(Some(id));
        }
    }

    pub(crate) fn needs_refresh(&self) -> bool {
        self.error == Some(Error::SavedNeedsRefresh)
    }

    fn reopen_schedule(&self, item: Active, focus: &mut Focus) -> Option<WorkspaceView> {
        if self.busy
            || self.needs_refresh()
            || self.draft.project != Some(item.project)
            || item.work != Work::UnresolvedSchedule
            || !self.data.active.contains(&item)
        {
            return None;
        }
        focus.run = Some(item.run);
        focus.task = None;
        Some(WorkspaceView::Runs)
    }

    fn edit(&mut self, draft: Draft) {
        self.page = None;
        self.generation += 1;
        self.draft = draft;
        self.error = None;
        self.confirming = false;
    }

    fn select(&mut self, id: Option<ProjectId>) {
        let project = id
            .and_then(|id| self.data.project(id))
            .or_else(|| self.data.projects.first());
        self.edit(project.map(Draft::project).unwrap_or_default());
    }
}

async fn load(expected: i64, change: Option<Change>) -> Result<Catalog, Error> {
    let dir = profile_path().ok_or(Error::Storage)?;
    let db = crate::open_journal(&dir)
        .await
        .map_err(|error| match error {
            clarification::Error::NewerSchema => Error::NewerSchema,
            _ => Error::Storage,
        })?;
    match change {
        Some(change) => db.change_catalog(expected, change).await,
        None => db.catalog().await,
    }
}

pub(crate) fn dispatch(mut state: Signal<State>, mut count: Signal<usize>, change: Option<Change>) {
    if state.peek().busy || (change.is_some() && state.peek().needs_refresh()) {
        return;
    }
    let previous = match &change {
        Some(Change::Recover(id, _)) => Some(*id),
        _ => state.peek().draft.project,
    };
    let creating = matches!(change, Some(Change::Create(..)));
    let refresh = change.is_none();
    let revision = state.peek().data.revision;
    state.write().busy = true;
    spawn(async move {
        let result = load(revision, change).await;
        let mut state = state.write();
        state.busy = false;
        match result {
            Ok(data) => {
                count.set(data.projects.len());
                let selected = if creating {
                    data.projects.last().map(|p| p.id)
                } else {
                    previous
                };
                let preserve = refresh && data.revision == revision;
                state.inspection += 1;
                state.data = data;
                state.error = None;
                state.confirming = false;
                if !preserve {
                    state.select(selected);
                }
            }
            Err(_) if state.needs_refresh() => {}
            Err(error) => state.error = Some(error),
        }
    });
}

#[component]
pub(crate) fn Status(language: Language, target: Target) -> Element {
    let status = use_resource(move || {
        let target = target.clone();
        async move { checkout_status(&target).await }
    });
    let copy = language.catalog();
    match status.read().as_ref() {
        Some(Ok(info)) => {
            let branch = info.branch.as_deref().unwrap_or(copy.detached);
            let dirty = if info.dirty { copy.dirty } else { copy.clean };
            rsx! { small { "{language.workspace().local} · {branch} · {dirty}" } }
        }
        Some(Err(issue)) => {
            let text = match issue {
                CheckoutIssue::Missing => language.workspace().missing,
                CheckoutIssue::Permission => language.workspace().denied,
                CheckoutIssue::Unavailable => copy.unavailable,
            };
            rsx! { small { class: "notice", "{text}" } }
        }
        None => rsx! { small { {copy.checking} } },
    }
}

#[component]
pub(crate) fn Projects(
    language: Language,
    mut state: Signal<State>,
    count: Signal<usize>,
    focus: Option<Signal<Focus>>,
    reopen: EventHandler<WorkspaceView>,
) -> Element {
    let view = state.read();
    let copy = language.catalog();
    let draft = &view.draft;
    let selected = draft.project.and_then(|id| view.data.project(id));
    let archived = selected.is_some_and(|p| p.archived);
    let active = selected.is_some_and(|p| view.data.busy(p.id));
    let busy = view.busy || view.needs_refresh();
    let loading = view.busy;
    let generation = view.generation;
    let mut edit = move |draft| {
        if !state.peek().busy && state.peek().generation == generation {
            state.write().edit(draft);
        }
    };
    let send = move |change| {
        if state.peek().generation == generation {
            dispatch(state, count, Some(change));
        }
    };
    let title = match (draft.registering, draft.project, draft.repository) {
        (true, _, Some(_)) => copy.reattach,
        (true, _, _) => copy.attach,
        (_, Some(_), _) => copy.details,
        _ => copy.new_project,
    };
    rsx! {
        div { class: "canvas catalog",
            section { class: "rail",
                strong { "{language.messages().projects}" }
                button { id: "catalog-new", disabled: busy, aria_pressed: draft.project.is_none(),
                    onclick: move |_| edit(Draft::default()), {copy.new_project}
                }
                for project in &view.data.projects {
                    {{
                        let id = project.id;
                        let current = draft.project == Some(id);
                        rsx! {
                            button { key: "{id}", class: "catalog-project", disabled: busy, aria_pressed: current,
                                onclick: move |_| state.write().select(Some(id)),
                                "{project.name}"
                                if project.archived { small { {copy.archived} } }
                                if view.data.busy(id) { small { {copy.active} } }
                            }
                        }
                    }}
                }
                button { id: "catalog-refresh", disabled: loading, onclick: move |_| dispatch(state, count, None),
                    {copy.refresh}
                }
            }
            if let (Some(page), Some(project)) = (view.page, selected) {
                for id in [project.id] {
                    ProjectPage {
                        key: "{id}-{view.inspection}",
                        language, page, project: id, name: project.name.clone(), archived: project.archived,
                        back: move |_| state.write().page = None
                    }
                }
            } else {
            section { class: "catalog-center",
                if selected.is_none() && !view.data.unassigned.is_empty() {
                    h2 { {copy.unassigned} }
                    p { {copy.recovery_hint} }
                    for item in &view.data.unassigned {
                        {{
                            let id = item.project;
                            rsx! {
                                div { key: "{item.run}",
                                    code { "{id}" }
                                    PendingPlan { language, run: item.run }
                                    button { "data-recover": "{id}", disabled: busy || draft.name.trim().is_empty() || !draft.t3.is_empty(),
                                        onclick: move |_| {
                                            let name = state.peek().draft.name.trim().to_owned();
                                            send(Change::Recover(id, name));
                                        },
                                        {copy.recover}
                                    }
                                }
                            }
                        }}
                    }
                }
                if let Some(project) = selected {
                    {{
                        let id = project.id;
                        rsx! {
                            h1 { "{project.name}" }
                            div { class: "implementation-actions",
                                button { disabled: busy, onclick: move |_| state.write().select(Some(id)),
                                    {copy.details}
                                }
                                button { id: "project-history", disabled: busy, onclick: move |_| state.write().page = Some(Page::History),
                                    {language.history().history}
                                }
                                button { id: "project-settings", disabled: busy, onclick: move |_| state.write().page = Some(Page::Settings),
                                    {language.history().settings}
                                }
                            }
                            if active {
                                p { class: "notice", {copy.busy_hint} }
                                for item in view.data.active.iter().filter(|a| a.project == id) {
                                    {{
                                        let item = *item;
                                        match item.work {
                                            Work::Planning => rsx! { PendingPlan { key: "{item.run}", language, run: item.run } },
                                            Work::Clarification => rsx! {
                                                button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Clarification),
                                                    {copy.reopen_clarification} small { "{item.run}" }
                                                }
                                            },
                                            Work::UnresolvedSchedule => rsx! {
                                                button { disabled: busy, onclick: move |_| {
                                                    if let Some(mut focus) = focus
                                                        && let Some(next) = state.peek().reopen_schedule(item, &mut focus.write()) {
                                                        reopen.call(next);
                                                    }
                                                },
                                                    {language.view(WorkspaceView::Runs)} small { "{item.run}" }
                                                }
                                            },
                                            Work::Implementation(_) => rsx! {
                                                button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Implementation),
                                                    {copy.reopen_implementation} small { "{item.run}" }
                                                }
                                            },
                                        }
                                    }}
                                }
                            }
                            h2 { {copy.repositories} " · {project.repositories.len()}" }
                            for repo in &project.repositories {
                                {{
                                    let entry = repo.clone();
                                    let reg = &repo.registration;
                                    rsx! {
                                        button { key: "{repo.id}-{view.inspection}", class: "catalog-repo", disabled: busy,
                                            aria_pressed: draft.repository == Some(repo.id),
                                            onclick: move |_| edit(Draft::repository(id, Some(&entry))),
                                            if matches!(reg.target, Target::T3(_)) {
                                                small { {copy.reference_only} }
                                            } else {
                                                Status { language, target: reg.target.clone() }
                                            }
                                            strong { "{location(&reg.target)}" }
                                            small { {copy.base} " · {reg.base}" }
                                            for command in &reg.checks { code { "{command}" } }
                                            if view.data.active.iter().any(|a| a.work == Work::Implementation(repo.id)) {
                                                small { class: "notice", {copy.active} }
                                            }
                                        }
                                    }
                                }}
                            }
                            if !archived {
                                button { id: "catalog-attach", disabled: busy, onclick: move |_| edit(Draft::repository(id, None)),
                                    {copy.attach}
                                }
                            }
                        }
                    }}
                } else {
                    h1 { {copy.setup} }
                    p { {copy.setup_hint} }
                }
            }
            {rsx! { section { class: "inspector catalog-editor", key: "{generation}",
                h2 { "{title}" }
                if let Some(error) = view.error {
                    p { class: "notice", role: "alert", "{language.catalog_error(error)}" }
                }
                if loading { small { role: "status", {copy.updating} } }
                if draft.registering {
                    RepositoryFields { language, state, disabled: busy || archived || (active && draft.repository.is_some()) }
                } else {
                    label { r#for: "catalog-name", {copy.name} }
                    input { id: "catalog-name", disabled: busy || archived, initial_value: "{draft.name}",
                        oninput: move |e| state.write().draft.name = e.value()
                    }
                    label { r#for: "catalog-t3", {copy.t3_id} }
                    input { id: "catalog-t3", disabled: busy || archived || active, initial_value: "{draft.t3}",
                        oninput: move |e| state.write().draft.t3 = e.value()
                    }
                    small { {copy.t3_hint} }
                }
                if !archived {
                    button { class: "primary", id: "catalog-save", disabled: busy || (active && draft.repository.is_some()),
                        onclick: move |_| {
                            let next = state.peek().draft.save();
                            match next {
                                Ok(change) => send(change),
                                Err(error) => state.write().error = Some(error),
                            }
                        },
                        {copy.save}
                    }
                }
                if let Some(id) = draft.project {
                    if draft.registering {
                        button { disabled: busy, onclick: move |_| state.write().select(Some(id)), {copy.back} }
                    } else if archived {
                        button { id: "catalog-restore", disabled: busy, onclick: move |_| send(Change::Restore(id)),
                            {copy.restore} }
                    } else {
                        button { id: "catalog-archive", disabled: busy || active, onclick: move |_| send(Change::Archive(id)),
                            {copy.archive} }
                    }
                    if !draft.registering || (draft.repository.is_some() && !archived) {
                        {{
                            let repository = draft.repository;
                            let remove = if repository.is_some() { copy.detach } else { copy.remove };
                            rsx! {
                                if view.confirming {
                                    p { class: "notice", {copy.confirm} }
                                    button { disabled: busy, onclick: move |_| state.write().confirming = false, {copy.cancel} }
                                    button { id: "catalog-confirm", disabled: busy || active, onclick: move |_| send(match repository {
                                        Some(repo) => Change::Detach(id, repo),
                                        None => Change::Remove(id),
                                    }), "{remove}" }
                                } else {
                                    button { id: "catalog-remove", disabled: busy || active, onclick: move |_| state.write().confirming = true,
                                        "{remove}…" }
                                }
                            }
                        }}
                    }
                }
            } }}
            }
        }
    }
}

#[component]
fn RepositoryFields(language: Language, mut state: Signal<State>, disabled: bool) -> Element {
    let view = state.read();
    let draft = &view.draft;
    let copy = language.catalog();
    rsx! {
        if draft.repository.is_none() {
            label { class: "catalog-option",
                input { id: "catalog-linked", r#type: "checkbox", checked: draft.linked, disabled,
                    onchange: move |event| {
                        let mut view = state.write();
                        view.draft.linked = event.checked();
                        view.draft.location.clear();
                    }
                }
                {copy.t3_reference}
            }
        }
        label { r#for: "catalog-location",
            if draft.linked { {copy.opaque} }
            else { {copy.path} }
        }
        {rsx! { input { id: "catalog-location", key: "{draft.linked}", "data-linked": "{draft.linked}", disabled, initial_value: "{draft.location}",
            oninput: move |event| state.write().draft.location = event.value()
        } }}
        small {
            if draft.linked { {copy.opaque_hint} }
            else { {copy.path_hint} }
        }
        label { r#for: "catalog-base", {copy.base} }
        input { id: "catalog-base", disabled, initial_value: "{draft.base}",
            oninput: move |event| state.write().draft.base = event.value()
        }
        label { r#for: "catalog-checks", {copy.commands} }
        textarea { id: "catalog-checks", rows: 3, disabled, initial_value: "{draft.checks}",
            oninput: move |event| state.write().draft.checks = event.value()
        }
        small { {copy.commands_hint} }
    }
}

#[component]
fn PendingPlan(language: Language, run: RunId) -> Element {
    let saved = use_resource(move || async move {
        let db = crate::open_journal(&profile_path()?).await.ok()?;
        db.generation(run).await.ok()?
    });
    let copy = language.catalog();
    rsx! {
        details {
            summary { {copy.reopen_plan} }
            code { "{run}" }
            match saved.read().as_ref() {
                Some(Some(plan)) => rsx! {
                    p { "{plan.input.brief}" }
                    for criterion in &plan.input.criteria { p { "{criterion}" } }
                    p { "T3 Code · {plan.t3_project}" }
                    code { "{plan.thread_title()}" }
                    crate::history::RecordedSettings { language, run }
                    if let Some(binding) = &plan.binding {
                        p { "T3 Code · {binding.thread}" }
                    }
                    if plan.state.waiting_for_answer() {
                        small { "{language.inbox().pending}" }
                    } else {
                        small { {copy.inspect_plan} }
                    }
                },
                Some(None) => rsx! { p { class: "notice", "{language.catalog_error(Error::Storage)}" } },
                None => rsx! { small { {copy.loading} } },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_a_schedule_selects_the_clicked_run_and_rejects_late_clicks() {
        let project = ProjectId::parse(&RunId::new().to_string()).unwrap();
        let first = Active {
            project,
            run: RunId::new(),
            work: Work::UnresolvedSchedule,
        };
        let second = Active {
            run: RunId::new(),
            ..first
        };
        let mut state = State::default();
        state.draft.project = Some(project);
        state.data.active = vec![first, second];
        let mut focus = Focus {
            run: Some(first.run),
            task: Some((first.run, "one".to_owned().try_into().unwrap())),
            ..Default::default()
        };
        assert_eq!(
            state.reopen_schedule(second, &mut focus),
            Some(WorkspaceView::Runs)
        );
        assert_eq!(focus.run, Some(second.run));
        assert!(focus.task.is_none());

        state.draft.project = Some(ProjectId::parse(&RunId::new().to_string()).unwrap());
        assert_eq!(state.reopen_schedule(first, &mut focus), None);
        assert_eq!(focus.run, Some(second.run));
    }
}
