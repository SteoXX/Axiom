use crate::{canvas::WorkspaceView, messages::Language, profile_path};
use axiom_engine::{
    catalog::{Catalog, Change, Error, Project, Registration, Repository, Target, Work},
    clarification::{self, ProjectId},
    ids::{RepositoryId, RunId},
    planning::Journal,
};
use axiom_infrastructure::{SqliteJournal, catalog::inspect_checkout};
use dioxus::prelude::*;

#[derive(Default)]
pub(crate) struct State {
    data: Catalog,
    pub busy: bool,
    error: Option<Error>,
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

fn location(target: &Target) -> String {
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
    fn edit(&mut self, draft: Draft) {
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
    let db = SqliteJournal::open(&dir)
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
    if state.peek().busy {
        return;
    }
    let previous = state.peek().draft.project;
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
            Err(error) => state.error = Some(error),
        }
    });
}

#[component]
fn Status(language: Language, target: Target) -> Element {
    let status = use_resource(move || {
        let target = target.clone();
        async move { inspect_checkout(&target).await }
    });
    let tr = |en, it| language.translated(en, it);
    match status.read().as_ref() {
        Some(Ok(info)) => {
            let branch = info
                .branch
                .as_deref()
                .unwrap_or(tr("Detached HEAD", "HEAD scollegato"));
            let dirty = if info.dirty {
                tr("Local changes", "Modifiche locali")
            } else {
                tr("Clean", "Nessuna modifica")
            };
            rsx! { small { "{branch} · {dirty}" } }
        }
        Some(Err(_)) => {
            rsx! { small { class: "notice", {tr("Unavailable · Check the path or Git", "Non disponibile · Verifica il percorso o Git")} } }
        }
        None => rsx! { small { {tr("Checking checkout…", "Verifica del checkout…")} } },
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
    let tr = move |en, it| language.translated(en, it);
    let draft = &view.draft;
    let selected = draft.project.and_then(|id| view.data.project(id));
    let archived = selected.is_some_and(|p| p.archived);
    let active = selected.is_some_and(|p| view.data.busy(p.id));
    let busy = view.busy;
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
        (true, _, Some(_)) => tr("Edit or reattach", "Modifica o ricollega"),
        (true, _, _) => tr("Attach repository", "Collega repository"),
        (_, Some(_), _) => tr("Project details", "Dettagli progetto"),
        _ => tr("New project", "Nuovo progetto"),
    };
    rsx! {
        div { class: "canvas catalog",
            section { class: "rail",
                strong { "{language.messages().projects}" }
                button { id: "catalog-new", disabled: busy, aria_pressed: draft.project.is_none(),
                    onclick: move |_| edit(Draft::default()), {tr("New project", "Nuovo progetto")}
                }
                for project in &view.data.projects {
                    {{
                        let id = project.id;
                        let current = draft.project == Some(id);
                        rsx! {
                            button { key: "{id}", class: "catalog-project", disabled: busy, aria_pressed: current,
                                onclick: move |_| state.write().select(Some(id)),
                                "{project.name}"
                                if project.archived { small { {tr("Archived", "Archiviato")} } }
                                if view.data.busy(id) { small { {tr("Active work", "Lavoro in corso")} } }
                            }
                        }
                    }}
                }
                button { id: "catalog-refresh", disabled: busy, onclick: move |_| dispatch(state, count, None),
                    {tr("Refresh", "Aggiorna")}
                }
            }
            section { class: "catalog-center",
                if let Some(project) = selected {
                    {{
                        let id = project.id;
                        rsx! {
                            h1 { "{project.name}" }
                            button { disabled: busy, onclick: move |_| state.write().select(Some(id)),
                                {tr("Project details", "Dettagli progetto")}
                            }
                            if active {
                                p { class: "notice", {tr("Reopen active work before changing registrations.", "Riapri il lavoro in corso prima di modificare i collegamenti.")} }
                                for item in view.data.active.iter().filter(|a| a.project == id) {
                                    {{
                                        match item.work {
                                            Work::Planning => rsx! { PendingPlan { key: "{item.run}", language, run: item.run } },
                                            Work::Clarification => rsx! {
                                                button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Clarification),
                                                    {tr("Reopen clarification", "Riapri chiarimento")} small { "{item.run}" }
                                                }
                                            },
                                            Work::Implementation(_) => rsx! {
                                                button { disabled: busy, onclick: move |_| reopen.call(WorkspaceView::Implementation),
                                                    {tr("Reopen implementation", "Riapri implementazione")} small { "{item.run}" }
                                                }
                                            },
                                        }
                                    }}
                                }
                            }
                            h2 { {tr("Repositories", "Repository")} " · {project.repositories.len()}" }
                            for repo in &project.repositories {
                                {{
                                    let entry = repo.clone();
                                    let reg = &repo.registration;
                                    rsx! {
                                        button { key: "{repo.id}-{view.inspection}", class: "catalog-repo", disabled: busy,
                                            aria_pressed: draft.repository == Some(repo.id),
                                            onclick: move |_| edit(Draft::repository(id, Some(&entry))),
                                            if matches!(reg.target, Target::T3(_)) {
                                                small { {tr("T3 Code · Reference only", "T3 Code · Solo riferimento")} }
                                            } else {
                                                Status { language, target: reg.target.clone() }
                                            }
                                            strong { "{location(&reg.target)}" }
                                            small { {tr("Base branch", "Branch di base")} " · {reg.base}" }
                                            for command in &reg.checks { code { "{command}" } }
                                            if view.data.active.iter().any(|a| a.work == Work::Implementation(repo.id)) {
                                                small { class: "notice", {tr("Active work", "Lavoro in corso")} }
                                            }
                                        }
                                    }
                                }}
                            }
                            if !archived {
                                button { id: "catalog-attach", disabled: busy, onclick: move |_| edit(Draft::repository(id, None)),
                                    {tr("Attach repository", "Collega repository")}
                                }
                            }
                        }
                    }}
                } else {
                    h1 { {tr("Set up a project", "Configura un progetto")} }
                    p { {tr("Group repositories and save the checks for each one. You can work offline.", "Raggruppa i repository e salva le verifiche di ciascuno. Puoi lavorare offline.")} }
                }
            }
            {rsx! { section { class: "inspector catalog-editor", key: "{generation}",
                h2 { "{title}" }
                if let Some(error) = view.error {
                    p { class: "notice", role: "alert", "{language.catalog_error(error)}" }
                }
                if busy { small { role: "status", {tr("Updating…", "Aggiornamento…")} } }
                if draft.registering {
                    RepositoryFields { language, state, disabled: busy || archived || (active && draft.repository.is_some()) }
                } else {
                    label { r#for: "catalog-name", {tr("Project name", "Nome progetto")} }
                    input { id: "catalog-name", disabled: busy || archived, initial_value: "{draft.name}",
                        oninput: move |e| state.write().draft.name = e.value()
                    }
                    label { r#for: "catalog-t3", {tr("Local T3 project ID (optional)", "ID progetto T3 locale (facoltativo)")} }
                    input { id: "catalog-t3", disabled: busy || archived || active, initial_value: "{draft.t3}",
                        oninput: move |e| state.write().draft.t3 = e.value()
                    }
                    small { {tr("Use the original T3 ID to find active clarifications.", "Usa l’ID T3 originale per ritrovare i chiarimenti in corso.")} }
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
                        {tr("Save", "Salva")}
                    }
                }
                if let Some(id) = draft.project {
                    if draft.registering {
                        button { disabled: busy, onclick: move |_| state.write().select(Some(id)), {tr("Back to project", "Torna al progetto")} }
                    } else if archived {
                        button { id: "catalog-restore", disabled: busy, onclick: move |_| send(Change::Restore(id)),
                            {tr("Restore", "Ripristina")} }
                    } else {
                        button { id: "catalog-archive", disabled: busy || active, onclick: move |_| send(Change::Archive(id)),
                            {tr("Archive", "Archivia")} }
                    }
                    if !draft.registering || (draft.repository.is_some() && !archived) {
                        {{
                            let repository = draft.repository;
                            let remove = if repository.is_some() { tr("Detach repository", "Scollega repository") } else { tr("Remove project", "Rimuovi progetto") };
                            rsx! {
                                if view.confirming {
                                    p { class: "notice", {tr("Only the catalog entry will be removed. Checkouts and saved work stay in place.", "Verrà rimossa solo la voce del catalogo. I checkout e il lavoro salvato resteranno intatti.")} }
                                    button { disabled: busy, onclick: move |_| state.write().confirming = false, {tr("Cancel", "Annulla")} }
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

#[component]
fn RepositoryFields(language: Language, mut state: Signal<State>, disabled: bool) -> Element {
    let view = state.read();
    let draft = &view.draft;
    let tr = move |en, it| language.translated(en, it);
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
                {tr("T3 Code reference", "Riferimento T3 Code")}
            }
        }
        label { r#for: "catalog-location",
            if draft.linked { {tr("Opaque T3 reference", "Riferimento opaco T3")} }
            else { {tr("Absolute checkout path", "Percorso assoluto del checkout")} }
        }
        {rsx! { input { id: "catalog-location", key: "{draft.linked}", "data-linked": "{draft.linked}", disabled, initial_value: "{draft.location}",
            oninput: move |event| state.write().draft.location = event.value()
        } }}
        small {
            if draft.linked { {tr("Stored as supplied. No local access or delegation.", "Salvato come fornito. Nessun accesso locale o delega.")} }
            else { {tr("Use a trusted Git checkout. If it moved, enter its new path.", "Usa un checkout Git attendibile. Se è stato spostato, inserisci il nuovo percorso.")} }
        }
        label { r#for: "catalog-base", {tr("Base branch", "Branch di base")} }
        input { id: "catalog-base", disabled, initial_value: "{draft.base}",
            oninput: move |event| state.write().draft.base = event.value()
        }
        label { r#for: "catalog-checks", {tr("Verification commands", "Comandi di verifica")} }
        textarea { id: "catalog-checks", rows: 3, disabled, initial_value: "{draft.checks}",
            oninput: move |event| state.write().draft.checks = event.value()
        }
        small { {tr("One per line. Saving runs no checks. Keep secrets out.", "Uno per riga. Il salvataggio non avvia verifiche. Non inserire segreti.")} }
    }
}

#[component]
fn PendingPlan(language: Language, run: RunId) -> Element {
    let saved = use_resource(move || async move {
        let db = SqliteJournal::open(&profile_path()?).await.ok()?;
        db.generation(run).await.ok()?
    });
    let tr = move |en, it| language.translated(en, it);
    rsx! {
        details {
            summary { {tr("Reopen pending plan", "Riapri piano in sospeso")} }
            code { "{run}" }
            match saved.read().as_ref() {
                Some(Some(plan)) => rsx! {
                    p { "{plan.input.brief}" }
                    for criterion in &plan.input.criteria { p { "{criterion}" } }
                    if let Some(binding) = &plan.binding {
                        p { "T3 Code · {binding.thread}" }
                    }
                    small { {tr("Check the original planning turn in T3 Code.", "Controlla il turno di pianificazione originale in T3 Code.")} }
                },
                Some(None) => rsx! { p { class: "notice", "{language.catalog_error(Error::Storage)}" } },
                None => rsx! { small { {tr("Loading…", "Caricamento…")} } },
            }
        }
    }
}
