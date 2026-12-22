mod verification;

use crate::{
    canvas::WorkspaceView,
    history::{Page, ProjectPage},
    messages::Language,
    profile_path,
};
use axiom_background::workflows::BindingError;
use axiom_engine::{
    catalog::{Catalog, Change, Error, Project, Registration, Repository, Target, Work},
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
    pub(crate) refreshing: bool,
    pub(crate) error: Option<Error>,
    draft: Draft,
    generation: u64,
    inspection: u64,
    confirming: bool,
    binding: Option<BindingError>,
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
    verification: verification::Editor,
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
            draft.verification =
                verification::Editor::restore(reg.profile.clone(), &draft.location);
        }
        draft
    }

    fn save(&self) -> Result<Change, Error> {
        if self.registering {
            let project = self.project.ok_or(Error::Stale)?;
            let profile = self.verification.save(&self.location)?;
            let reg = Registration {
                profile: None,
                target: if self.linked {
                    Target::T3(self.location.clone())
                } else {
                    Target::Local(self.location.clone().into())
                },
                base: self.base.clone(),
                checks: profile.as_ref().map_or_else(
                    || self.checks.lines().map(String::from).collect(),
                    |profile| profile.commands(),
                ),
                profile,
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
        matches!(
            self.error,
            Some(Error::SavedNeedsRefresh | Error::Unconfirmed)
        )
    }

    fn edit(&mut self, draft: Draft) {
        self.page = None;
        self.generation += 1;
        self.draft = draft;
        self.error = None;
        self.confirming = false;
        self.binding = None;
    }

    fn select(&mut self, id: Option<ProjectId>) {
        let project = id
            .and_then(|id| self.data.project(id))
            .or_else(|| self.data.projects.first());
        self.edit(project.map(Draft::project).unwrap_or_default());
    }
}

fn bind_planning(mut state: Signal<State>, count: Signal<usize>, id: ProjectId, revision: i64) {
    use axiom_background::workflows::{Command, Reply};
    if state.peek().busy || state.peek().needs_refresh() || state.peek().data.revision != revision {
        return;
    }
    state.write().busy = true;
    state.write().binding = None;
    crate::canvas::spawn_for_tool(state, async move {
        let reply = crate::lifecycle::submit(Command::BindPlanning(revision, id)).await;
        state.write().busy = false;
        match reply {
            Ok(Reply::Binding(Ok(()))) => {
                // Force the catalog projection to replace the old draft.
                state.write().error = Some(Error::SavedNeedsRefresh);
                dispatch(state, count, None);
            }
            Ok(Reply::Binding(Err(problem))) => state.write().binding = Some(problem),
            _ => state.write().binding = Some(BindingError::Unconfirmed),
        }
    });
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
        Some(change) => {
            use axiom_background::workflows::{Command, Reply};
            let Ok(Reply::Catalog(result)) =
                crate::lifecycle::submit(Command::Catalog(expected, change)).await
            else {
                // Only a fresh catalog may authorize another edit. An
                // increased revision alone cannot identify our operation.
                return Err(Error::Unconfirmed);
            };
            result?;
            db.catalog().await.map_err(|_| Error::SavedNeedsRefresh)
        }
        None => db.catalog().await,
    }
}

/// External writes refresh the list without remounting an editor or
/// conferring a newer revision on a draft based on an older catalog.
pub(crate) fn observe(mut state: Signal<State>, mut count: Signal<usize>) {
    use_resource(move || {
        crate::lifecycle::epoch();
        let revision = state.peek().data.revision;
        async move {
            if revision == 0 && state.peek().busy {
                return;
            }
            let Ok(latest) = load(revision, None).await else {
                return;
            };
            let mut view = state.write();
            if view.busy || view.data.revision != revision {
                return;
            }
            if latest.revision != revision
                && (view.draft.registering
                    || (view.draft.project.is_none()
                        && (!view.draft.name.is_empty() || !view.draft.t3.is_empty()))
                    || view.confirming
                    || view.draft.project.is_some_and(|id| {
                        view.data.project(id).is_some_and(|p| {
                            p.name != view.draft.name
                                || p.local_t3.map(|v| v.to_string()).unwrap_or_default()
                                    != view.draft.t3
                        })
                    }))
            {
                view.error = Some(Error::Stale);
                return;
            }
            let current = view.draft.project;
            count.set(latest.projects.len());
            view.data = latest;
            if view.data.revision != revision {
                view.select(current);
            }
        }
    });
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
    state.write().refreshing = refresh;
    spawn(async move {
        let result = load(revision, change).await;
        let mut state = state.write();
        state.busy = false;
        state.refreshing = false;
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
    reopen: EventHandler<WorkspaceView>,
) -> Element {
    let view = state.read();
    let copy = language.catalog();
    let draft = &view.draft;
    let selected = draft.project.and_then(|id| view.data.project(id));
    let ready = crate::setup::worker_ready();
    let mut unassigned = Vec::<(ProjectId, Vec<RunId>)>::new();
    if selected.is_none() {
        for entry in &view.data.unassigned {
            if let Some((_, runs)) = unassigned.iter_mut().find(|(id, _)| *id == entry.project) {
                runs.push(entry.run);
            } else {
                unassigned.push((entry.project, vec![entry.run]));
            }
        }
    }
    let unchanged = !draft.registering
        && selected.is_some_and(|p| {
            draft.name.trim() == p.name
                && draft.t3 == p.local_t3.map(|id| id.to_string()).unwrap_or_default()
        });
    let revision = view.data.revision;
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
                // A background lease finishing can refresh the catalog while
                // the operator edits settings. Preserve the mounted draft.
                for (id, epoch) in [(project.id, if page == Page::Settings { 0 } else { view.inspection })] {
                    ProjectPage {
                        key: "{id}-{epoch}",
                        language, page, project: id, name: project.name.clone(), archived: project.archived,
                        back: move |_| state.write().page = None
                    }
                }
            } else {
            section { class: "catalog-center",
                if selected.is_none() {
                    h1 { {copy.setup} }
                    p { {copy.setup_hint} }
                }
                if !unassigned.is_empty() {
                    h2 { {copy.unassigned} }
                    p { {copy.recovery_hint} }
                    for (id,runs) in unassigned {
                        div { key:"{id}",class:"catalog-recovery",
                            code { "{id}" }
                            for run in runs { PendingPlan {key:"{run}",language,run} }
                            button { "data-recover": "{id}", disabled: busy || draft.name.trim().is_empty() || !draft.t3.is_empty(),
                                onclick: move |_| {
                                    let name = state.peek().draft.name.trim().to_owned();
                                    send(Change::Recover(id, name));
                                },
                                {copy.recover}
                            }
                        }
                    }
                }
                if let Some(project) = selected {
                    {{
                        let id = project.id;
                        rsx! {
                            h1 { "{project.name}" }
                            div { class: "implementation-actions",
                                if draft.registering {
                                    button { disabled:busy, onclick:move |_|state.write().select(Some(id)),{copy.details} }
                                }
                                if !project.archived {
                                    button { id: "project-request", class:"primary", disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Request),
                                        {language.view(WorkspaceView::Request)}
                                    }
                                    button { id: "project-product", disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Product),
                                        {language.view(WorkspaceView::Product)}
                                    }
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
                                if view.data.pending_checks.iter().any(|(project,_)| *project == id) {
                                    button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Defects),
                                        {language.view(WorkspaceView::Defects)}
                                    }
                                }
                                for item in view.data.active.iter().filter(|a| a.project == id) {
                                    {{
                                        match item.work {
                                            Work::Planning => rsx! { PendingPlan { key: "{item.run}", language, run: item.run } },
                                            Work::Clarification => rsx! {
                                                button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Clarification),
                                                    {copy.reopen_clarification} small { "{item.run}" }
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
                    if !active {small { {copy.t3_hint} }}
                    if let Some(project)=selected.filter(|p|!active && !p.archived && p.local_t3.is_none()
                        && !p.repositories.is_empty() && p.repositories.iter().all(|r| matches!(r.registration.target,Target::Local(_)))) {
                        {{
                            let id=project.id;
                            let tr=move |en,it|language.translated(en,it);
                            rsx!{
                                small {{tr("Register an empty private folder in T3 for planning. This action shares no checkout and starts no turn.","Registra una cartella privata vuota in T3 per la pianificazione. Nessun repository condiviso e nessun turno avviato.")}}
                                if !ready {
                                    small {{tr("Start the dedicated service and check worker access in Settings.","Avvia il servizio dedicato e verifica l’accesso degli esecutori in Impostazioni.")}}
                                }
                                if let Some(problem)=view.binding {
                                    p {class:"notice",role:"alert",{match problem {
                                        BindingError::Changed=>tr("The project changed. Refresh and check current work.","Il progetto è cambiato. Aggiorna e verifica le attività correnti."),
                                        BindingError::Unavailable=>tr("Check the engine and dedicated worker in Settings.","Verifica il motore e l’esecutore dedicato in Impostazioni."),
                                        BindingError::Unconfirmed=>tr("Registration unconfirmed. Refresh Projects and inspect the original project in T3. Enter its ID above if still missing. Do not retry.","Registrazione non confermata. Aggiorna Progetti e controlla il progetto originale in T3. Se manca ancora, inserisci l’ID qui sopra. Non riprovare."),
                                    }}}
                                }
                                button {id:"catalog-bind-t3", disabled:busy || active || !ready || !draft.t3.is_empty() || draft.name!=project.name || view.binding==Some(BindingError::Unconfirmed),
                                    onclick:move |_|bind_planning(state,count,id,revision),
                                    {tr("Create T3 planning project","Crea progetto di pianificazione T3")}
                                }
                            }
                        }}
                    }
                }
                if !archived {
                    button { class: "primary", id: "catalog-save", disabled: busy || unchanged || (active && draft.repository.is_some())
                            || !draft.verification.can_save(&draft.location),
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
                        view.draft.verification = verification::Editor::default();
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
            oninput: move |event| {
                let mut view = state.write();
                view.draft.verification.invalidate_scan();
                view.draft.location = event.value();
            },
            onblur: move |_| { if !disabled { verification::discover_on_blur(state); } }
        } }}
        small {
            if draft.linked { {copy.opaque_hint} }
            else { {copy.path_hint} }
        }
        label { r#for: "catalog-base", {copy.base} }
        input { id: "catalog-base", disabled, initial_value: "{draft.base}",
            oninput: move |event| state.write().draft.base = event.value()
        }
        if !draft.linked {
            verification::VerificationEditor { language, state, disabled }
        }
        if !draft.verification.has_profile() {
            details { class: "verification-manual", open: draft.linked,
                summary { {copy.commands} }
                label { r#for: "catalog-checks", {copy.commands} }
                textarea { id: "catalog-checks", disabled, initial_value: "{draft.checks}",
                    oninput: move |event| state.write().draft.checks = event.value()
                }
                small { {copy.commands_hint} }
            }
        }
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
            summary { {copy.reopen_plan} " · " {run.to_string()[30..].to_owned()} }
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
