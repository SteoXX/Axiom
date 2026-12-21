use crate::{
    catalog::{self, Projects},
    discovery::{DiscoveryPanel, Report},
    implementation::{self, ImplementationPanel},
    linked::{LinkedPanel, Targets},
    messages::Language,
    profile_path,
    workspace::{self, Frame, ProjectScreen},
};
use axiom_engine::clarification::{Error, Journal, Phase, Profile, ProjectId, Run, valid_input};
use axiom_infrastructure::SqliteJournal;
use dioxus::prelude::*;
#[cfg(test)]
use std::time::Duration;

#[derive(Default)]
struct View {
    busy: bool,
    run: Option<Run>,
    text: Option<String>,
    error: Option<Error>,
}

#[derive(Default)]
struct AnswerDraft {
    generation: u64,
    revision: Option<i64>,
    text: String,
}

impl AnswerDraft {
    // Drop both the text and the DOM control before every inspection.
    // Ignore late input from an editor for a previous decision.
    fn reset(&mut self) {
        self.detach();
        self.revision = None;
        self.text.clear();
    }

    fn detach(&mut self) {
        self.generation += 1;
    }

    fn edit(&mut self, generation: u64, revision: i64, text: String) {
        if self.generation == generation {
            self.revision = Some(revision);
            self.text = text;
        }
    }

    fn for_revision(&self, revision: i64) -> &str {
        if self.revision == Some(revision) {
            &self.text
        } else {
            ""
        }
    }
}

enum Action {
    Inspect,
    Start(String, String),
    Answer(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceView {
    Overview,
    Agents,
    Analytics,
    Defects,
    Product,
    Request,
    Runs,
    Pipeline,
    Changes,
    Review,
    History,
    Settings,
    Inbox,
    Projects,
    Clarification,
    Implementation,
    Linked,
}

async fn journal() -> Result<SqliteJournal, Error> {
    let dir = profile_path().ok_or(Error::Storage)?;
    crate::open_journal(&dir).await
}

pub(crate) fn eligible(discovery: Report) -> bool {
    matches!(discovery.read().as_ref(), Some(Ok((_, true))))
}

// Own in-flight work in the same persistent Canvas scope as its state,
// even when a nested form or inspector received the initiating event.
pub(crate) fn spawn_for_tool<T: 'static>(
    state: Signal<T>,
    task: impl Future<Output = ()> + 'static,
) {
    dioxus_core::Runtime::current().spawn(state.origin_scope(), task);
}

fn begin(
    mut view: Signal<View>,
    selected: Signal<WorkspaceView>,
    targets: Signal<Targets>,
    discovery: Report,
    action: Action,
) {
    // Recheck the live target even for queued events from the local editor.
    if *selected.peek() != WorkspaceView::Clarification {
        return;
    }
    let Some(available) = targets.peek().target.local_adapter(|| eligible(discovery)) else {
        return;
    };
    if view.peek().busy {
        return;
    }
    view.write().busy = true;
    view.write().error = None;
    spawn_for_tool(view, async move {
        match journal().await {
            Err(error) => view.set(View {
                error: Some(error),
                ..View::default()
            }),
            Ok(journal) => {
                if let Err(error) = drive(view, available, action).await {
                    let current = journal.current().await;
                    view.set(View {
                        error: Some(current.as_ref().err().copied().unwrap_or(error)),
                        run: current.ok().flatten(),
                        ..View::default()
                    });
                }
            }
        }
        view.write().busy = false;
    });
}

async fn drive(mut view: Signal<View>, available: bool, action: Action) -> Result<(), Error> {
    use axiom_background::workflows::{Clarify, Command, Reply};
    if !available {
        return Err(Error::Unavailable);
    }
    let revision = view.peek().run.as_ref().map_or(0, |run| run.revision);
    let intent = match action {
        Action::Inspect => Clarify::Inspect,
        Action::Start(project, brief) => Clarify::Start(ProjectId::parse(&project)?, brief),
        Action::Answer(answer) => {
            Clarify::Answer(view.peek().text.clone().ok_or(Error::Stale)?, answer)
        }
    };
    let result = match crate::lifecycle::submit(Command::Clarify(revision, intent)).await {
        Ok(Reply::Clarification(result)) => (*result)?,
        Err(axiom_background::Error::Paused) => return Err(Error::Paused),
        _ => return Err(Error::Uncertain),
    };
    let (run, text) = result.map_or((None, None), |(run, text)| (Some(run), text));
    view.set(View {
        run,
        text,
        ..View::default()
    });
    Ok(())
}

// A discovery result received in another tab needs one local inspection
// on return. Ordinary navigation must preserve unsent answers.
#[derive(Default)]
struct Hydration {
    pending: bool,
}

impl Hydration {
    fn on_discovery(&mut self, selected: WorkspaceView) -> bool {
        self.pending = true;
        self.on_entry(selected)
    }

    fn on_entry(&mut self, selected: WorkspaceView) -> bool {
        selected == WorkspaceView::Clarification && std::mem::take(&mut self.pending)
    }
}

#[component]
pub fn Canvas(
    language: Language,
    count: Signal<usize>,
    switch_language: EventHandler<()>,
) -> Element {
    let sessions = use_context_provider(workspace::Sessions::default);
    let mut catalog = use_signal(catalog::State::default);
    use_context_provider(|| catalog);
    crate::pipeline::provide_driver(catalog, count);
    use_effect(move || catalog::dispatch(catalog, count, None));
    catalog::observe(catalog, count);
    let saved = sessions.clone();
    use_effect(move || saved.reconcile(&catalog.read().data));
    let discovery = crate::discovery::use_report();
    let view = use_signal(View::default);
    let mut selected = use_signal(|| WorkspaceView::Overview);
    workspace::use_selection(catalog, selected, &sessions);
    let mut targets = use_signal(Targets::default);
    let mut implementation = use_signal(implementation::View::default);
    let implementation_draft = use_signal(implementation::Draft::default);
    implementation::use_observation(selected, implementation, discovery);
    let mut project = use_signal(String::new);
    let mut brief = use_signal(String::new);
    let mut answer = use_signal(AnswerDraft::default);
    let mut inspect = move || {
        answer.write().reset();
        begin(view, selected, targets, discovery, Action::Inspect);
    };
    let mut hydration = use_signal(Hydration::default);
    use_effect(move || {
        if discovery.read().is_some() && hydration.write().on_discovery(*selected.peek()) {
            inspect();
        }
    });
    let data = view.read();
    let labels = language.messages();
    let run = data.run.as_ref();
    let phase = run.map(|run| run.phase);
    let current = selected();
    // A catalog write may change the selected project. Local tool work
    // guards its own actions, never navigation or another project's draft.
    let locked = catalog.read().busy;
    let mut select = move |next: WorkspaceView| {
        if *selected.peek() == next
            // A linked decision may be ready while the catalog is still
            // refreshing. Only a mutation can change the selected project.
            || (catalog.peek().busy && !catalog.peek().refreshing)
            || (next == WorkspaceView::Linked && discovery.peek().is_none())
        {
            return;
        }
        if *selected.peek() == WorkspaceView::Clarification {
            answer.write().detach();
        }
        if matches!(next, WorkspaceView::Projects | WorkspaceView::Overview) {
            catalog::dispatch(catalog, count, None);
        }
        if next == WorkspaceView::Implementation {
            implementation.write().require_observation();
        }
        targets.write().show_linked(next == WorkspaceView::Linked);
        selected.set(next);
        if hydration.write().on_entry(next) {
            inspect();
        }
    };
    let active = catalog.read().current().cloned();
    let project_id = active.as_ref().map(|p| p.id);
    let planning = active
        .as_ref()
        .is_some_and(|p| (sessions.for_project(p).planning)());
    let navigate = EventHandler::new(select);
    if current == WorkspaceView::Overview {
        // Monitor links can change project and focus together. Only Canvas
        // allocates project signals so they outlive both screens.
        for project in &catalog.read().data.projects {
            sessions.for_project(project);
        }
    }
    let content = match current {
        WorkspaceView::Inbox => {
            let focus = active.as_ref().map(|p| sessions.for_project(p).focus);
            let initial = active
                .as_ref()
                .and_then(|p| sessions.for_project(p).focus.read().decision);
            // Allocate any session in Canvas, so its signals outlive the Inbox.
            let projects = catalog
                .read()
                .data
                .projects
                .iter()
                .map(|p| (p.id, sessions.for_project(p).focus))
                .collect::<Vec<_>>();
            let open_run = EventHandler::new(move |entry: crate::inbox::RunTarget| {
                let Some(&(_, mut focus)) = projects.iter().find(|(id, _)| *id == entry.project)
                else {
                    return;
                };
                catalog.write().choose(entry.project);
                if catalog.peek().current().map(|p| p.id) != Some(entry.project) {
                    return;
                }
                let run = entry.run;
                focus.write().run = Some(run);
                focus.write().task = entry.task.map(|task| (run, task));
                navigate.call(WorkspaceView::Pipeline);
            });
            rsx! {
                for key in [project_id] {
                    workspace::ProjectInbox { key: "{key:?}", language, discovery, project: key, initial, focus, open_run }
                }
            }
        }
        WorkspaceView::Projects => rsx! {
            Projects { language, state: catalog, count, reopen: move |next| {
                select(next);
                if next == WorkspaceView::Clarification {
                    inspect();
                }
            }}
        },
        WorkspaceView::Implementation => rsx! {
            ImplementationPanel { language, selected, discovery, state: implementation, draft: implementation_draft }
        },
        WorkspaceView::Linked => rsx! {
            if let Some(run) = run {
                aside { role: "status",
                    div {
                        strong { "{labels.local_project} · {language.phase(run.phase)}" }
                        p { "{run.project}" }
                    }
                }
            }
            LinkedPanel { language, targets }
        },
        WorkspaceView::Overview
        | WorkspaceView::Agents
        | WorkspaceView::Analytics
        | WorkspaceView::Defects
        | WorkspaceView::Product
        | WorkspaceView::Request
        | WorkspaceView::Runs
        | WorkspaceView::Pipeline
        | WorkspaceView::Changes
        | WorkspaceView::Review
        | WorkspaceView::History
        | WorkspaceView::Settings => {
            if let Some(project) = active {
                let session = sessions.for_project(&project);
                rsx! {
                    for id in [project.id] {
                        ProjectScreen { key: "{id}-{current:?}", project: project.clone(), language, discovery, current, session, navigate }
                    }
                }
            } else {
                if current == WorkspaceView::Settings {
                    rsx! { section {class:"workspace", h1 {"{language.view(current)}"} crate::lifecycle::Settings {language} } }
                } else {
                    rsx! { workspace::Empty { language, catalog, navigate } }
                }
            }
        }
        WorkspaceView::Clarification => {
            let offline = !eligible(discovery);
            let disabled = data.busy
                || offline
                || matches!(data.error, Some(Error::NewerSchema | Error::Storage));
            let revision = run.map_or(0, |run| run.revision);
            let generation = answer.read().generation;
            let draft = answer.read();
            let model = Profile::MODEL;
            let step = match phase {
                None | Some(Phase::Launching | Phase::Asking | Phase::Rejected) => 0,
                Some(Phase::Waiting | Phase::Sending) => 1,
                _ => 2,
            };
            rsx! {
                div { class: "canvas",
                    div { class: "rail",
                        strong { "T3 Code" }
                        span { "{labels.local_project}" }
                        if let Some(run) = run {
                            code { "{run.project}" }
                            if let Ok(id) = axiom_engine::ids::RunId::try_from(run.id) {
                                crate::history::RecordedSettings { key: "{id}", language, run: id }
                            }
                            if run.phase != Phase::Rejected { span { "Thread" } }
                            if let Some(thread) = run.thread {
                                code { id: "thread", "{thread}" }
                            } else if run.phase != Phase::Rejected {
                                code { "Axiom {run.id}" }
                            }
                        }
                    }
                    div { class: "pipeline",
                        ol {
                            for (index, label) in [labels.request, labels.decision, labels.result].into_iter().enumerate() {
                                li { aria_current: if step == index { "step" } else { "false" },
                                    span { "0{index + 1}" }
                                    strong { "{label}" }
                                }
                            }
                        }
                    }
                    div { class: "inspector",
                        h1 { "{labels.decision}" }
                        span { "Codex · {model} · {labels.effort}" }
                        div { role: "status", id: "status",
                            if let Some(phase) = phase { strong { "{language.phase(phase)}" } }
                            if data.busy || discovery.read().is_none() {
                                p { "{labels.contacting}" }
                            }
                            if let Some(error) = data.error {
                                p { class: "notice", "{language.problem(error)}" }
                            }
                        }
                        if let Some(text) = data.text.as_ref().filter(|_| !data.busy) {
                            if phase == Some(Phase::Waiting) {
                                label { key: "{generation}", r#for: "answer", id: "question", "{text}" }
                                textarea { id: "answer", rows: 3, disabled,
                                    initial_value: "{draft.for_revision(revision)}",
                                    oninput: move |event| answer.write().edit(generation, revision, event.value()) }
                                button { class: "primary", id: "send", disabled: disabled || !valid_input(draft.for_revision(revision)),
                                    onclick: move |_| {
                                        if generation == answer.peek().generation {
                                            let text = answer.peek().for_revision(revision).to_owned();
                                            answer.write().reset();
                                            begin(view, selected, targets, discovery, Action::Answer(text));
                                        }
                                    },
                                    "{labels.send}"
                                }
                            } else {
                                p { id: "result", "{text}" }
                            }
                        }
                        if run.is_none() || phase.is_some_and(Phase::terminal) {
                            label { r#for: "project", "{labels.project_id}" }
                            input { id: "project", initial_value: "{project}", oninput: move |event| project.set(event.value()) }
                            label { r#for: "brief", "{labels.request}" }
                            textarea { id: "brief", rows: 3, initial_value: "{brief}", oninput: move |event| brief.set(event.value()) }
                            small { "{labels.access_warning}" }
                            button { class: "primary", id: "start",
                                disabled: disabled || ProjectId::parse(&project()).is_err() || !valid_input(&brief()),
                                onclick: move |_| {
                                    begin(view, selected, targets, discovery, Action::Start(project(), brief()));
                                },
                                "{labels.start}"
                            }
                        }
                        if run.is_some() && phase != Some(Phase::Rejected) {
                            button { id: "inspect", disabled,
                                onclick: move |_| inspect(),
                                "{labels.inspect}"
                            }
                        }
                    }
                }
                DiscoveryPanel { language, discovery, busy: data.busy }
            }
        }
    };
    rsx! {
        Frame { language, switch_language, current, navigate, catalog, locked, discovery, planning,
            {content}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn leaving_a_busy_tool_does_not_cancel_its_task_or_change_the_new_view() {
        use std::{cell::Cell, rc::Rc};

        #[component]
        fn Tool(mut selected: Signal<WorkspaceView>, mut state: Signal<View>) -> Element {
            // Complete the operation only once the initiating panel is gone.
            let unmounted = use_hook(|| Rc::new(Cell::new(false)));
            let dropped = unmounted.clone();
            use_drop(move || dropped.set(true));
            use_hook(move || {
                spawn_for_tool(state, async move {
                    selected.set(WorkspaceView::Request);
                    while !unmounted.get() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    state.write().busy = false;
                });
            });
            rsx! { div {} }
        }

        fn shell(finished: Rc<Cell<bool>>) -> Element {
            let selected = use_signal(|| WorkspaceView::Implementation);
            let state = use_signal(|| View {
                busy: true,
                ..Default::default()
            });
            if selected() == WorkspaceView::Implementation {
                rsx! { Tool { selected, state } }
            } else {
                assert_eq!(selected(), WorkspaceView::Request);
                finished.set(!state.read().busy);
                rsx! { div {} }
            }
        }

        let finished = Rc::new(Cell::new(false));
        let mut dom = VirtualDom::new_with_props(shell, finished.clone());
        dom.rebuild_in_place();
        tokio::time::timeout(Duration::from_secs(2), async {
            while !finished.get() {
                dom.wait_for_work().await;
                dom.render_immediate(&mut dioxus_core::NoOpMutations);
            }
        })
        .await
        .expect("the Canvas must retain the in-flight task");
    }

    #[test]
    fn discovery_while_implementing_hydrates_local_once_on_return() {
        use WorkspaceView::*;
        let mut hydration = Hydration::default();
        assert!(!hydration.on_discovery(Implementation));
        assert!(!hydration.on_entry(Linked));
        assert!(hydration.on_entry(Clarification));
        assert!(!hydration.on_entry(Implementation));
        assert!(!hydration.on_entry(Clarification));
        assert!(hydration.on_discovery(Clarification));
        assert!(!hydration.on_entry(Clarification));
    }

    #[test]
    fn leaving_the_local_editor_preserves_only_the_current_revision() {
        let mut answer = AnswerDraft::default();
        let initial = answer.generation;
        answer.edit(initial, 7, "unsent".into());
        answer.detach();
        answer.edit(initial, 7, "late edit".into());
        assert_eq!(answer.for_revision(7), "unsent");
        assert_eq!(answer.for_revision(8), "");
        answer.reset();
        assert_eq!(answer.for_revision(7), "");
    }

    #[test]
    fn reinspection_discards_drafts_and_late_edits_from_the_old_question() {
        let mut answer = AnswerDraft::default();
        let initial = answer.generation;
        answer.edit(initial, 7, "draft".into());
        assert!(valid_input(&answer.text));
        answer.reset();
        assert_ne!(initial, answer.generation);
        answer.edit(initial, 7, "late input".into());
        assert!(!valid_input(&answer.text));
        answer.edit(answer.generation, 8, "new".into());
        assert_eq!(answer.text, "new");
    }
}
