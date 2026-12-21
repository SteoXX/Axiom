mod live;
mod monitor;
use super::navigation::Icon;
use super::*;
use axiom_engine::{
    catalog::Target,
    decisions::Decision,
    history::{Entry, History, Status},
    planning::{Generation, State, Task},
    quality::BudgetDecision,
};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
struct Snapshot {
    history: History,
    durations: BTreeMap<RunId, u64>,
    plans: Vec<Generation>,
    decisions: Vec<Decision>,
    stops: Vec<BudgetDecision>,
    disputes: Vec<axiom_infrastructure::inspection::Review>,
}

async fn load(id: ProjectId) -> Result<Snapshot, Error> {
    let db = journal().await?;
    Ok(Snapshot {
        history: db.history(id).await?,
        durations: db.durations(id).await?,
        disputes: db
            .disputed_reviews(Some(id))
            .await
            .map_err(|_| Error::Storage)?,
        plans: db.execution_plans(id).await?,
        decisions: db.inbox(Some(id)).await.map_err(|_| Error::Storage)?,
        stops: db.budget_inbox(Some(id)).await?,
    })
}

#[component]
pub(super) fn Dashboard(
    project: Project,
    language: Language,
    discovery: Report,
    focus: Signal<Focus>,
    current: WorkspaceView,
    viewport: Signal<crate::plan_graph::Viewport>,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let id = project.id;
    let mut refreshed = use_signal(|| 0u64);
    let mut snapshot = use_resource(move || {
        crate::lifecycle::epoch();
        load(id)
    });
    let live = matches!(current, WorkspaceView::Pipeline | WorkspaceView::Changes);
    let copy = language.workspace();
    rsx! {
        section { class:if live {"workspace live-workspace"}else{"workspace"}, "data-dashboard": "{id}",
            if !live {
            div { class: "workspace-title",
                div { h1 { "{language.view(current)}" }
                    p { "{project.name}" if project.archived { " · {language.catalog().archived}" } }
                }
                div { class: "implementation-actions",
                    button { id: "refresh-project", disabled: snapshot.read().is_none(), onclick: move |_| {
                        snapshot.restart();
                        refreshed += 1;
                    }, "{copy.refresh}" }
                    if !project.archived {
                        if current == WorkspaceView::Overview {
                            button { onclick: move |_| navigate.call(WorkspaceView::Product),
                                Icon { view: WorkspaceView::Product }
                                "{language.view(WorkspaceView::Product)}"
                            }
                        }
                        button { class: "primary", onclick: move |_| navigate.call(WorkspaceView::Request),
                            Icon { view: WorkspaceView::Request }
                            "{language.view(WorkspaceView::Request)}"
                        }
                    }
                }
            }
            if !ready(discovery) { p { class: "workspace-offline", role: "status", "{copy.offline}" } }
            }
            match snapshot.read().as_ref() {
                None => rsx! { p { role: "status", "{language.catalog().loading}" } },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.history_error(*error)}" } },
                Some(Ok(data)) if current == WorkspaceView::Overview => rsx! {
                    Overview { project: project.clone(), language, data: data.clone(), focus, navigate, discovery, refreshed }
                },
                Some(Ok(data)) if live => rsx! {
                    live::Pipeline { language, data:data.clone(), discovery, focus, viewport, navigate, current, refresh:move |_|snapshot.restart() }
                },
                Some(Ok(data)) => rsx! {
                    Runs { language, data: data.clone(), focus, navigate, discovery }
                },
            }
        }
    }
}

fn elapsed(seconds: Option<u64>, language: Language) -> String {
    seconds
        .map(|s| format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60))
        .unwrap_or_else(|| language.live().unknown.into())
}

fn short(id: RunId) -> String {
    id.to_string()[..8].to_string()
}

#[component]
fn RunButton(
    entry: Entry,
    language: Language,
    selected: bool,
    duration: Option<u64>,
    #[props(default)] recovery: bool,
    onclick: EventHandler<()>,
) -> Element {
    let title = entry
        .request
        .brief
        .as_deref()
        .unwrap_or(language.workflow(entry.request.workflow));
    rsx! {
        button { class: "run-row", "data-run": "{entry.run}", aria_pressed: selected, onclick: move |_| onclick.call(()),
            code { "{short(entry.run)}" }
            strong { "{title}" }
            if recovery {
                span {class:"run-status status-Waiting","{language.recovery().check}"}
            } else {
                span { class: "run-status status-{entry.status:?}", "{language.run_status(entry.status)}" }
            }
            code { class:"elapsed", title:language.live().duration, "{elapsed(duration,language)}" }
        }
    }
}

#[component]
fn Overview(
    discovery: Report,
    refreshed: Signal<u64>,
    project: Project,
    language: Language,
    data: Snapshot,
    mut focus: Signal<Focus>,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let copy = language.workspace();
    let products = crate::product::use_pending(Some(project.id));
    let product_count = crate::product::pending_count(products);
    let recovering = crate::recovery::use_items(Some(project.id));
    let rows = recovering.read();
    let recovery = rows
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map_or(&[][..], Vec::as_slice);
    let open: Vec<_> = data
        .history
        .entries
        .iter()
        .filter(|e| matches!(e.status, Status::Active | Status::Waiting))
        .collect();
    let recent: Vec<_> = data
        .history
        .entries
        .iter()
        .filter(|e| {
            matches!(e.status, Status::Finished | Status::Failed)
                || e.evidence.as_ref().is_some_and(|ev| ev.draft.is_some())
        })
        .take(5)
        .collect();
    let pending = product_count
        + data.decisions.len()
        + data.stops.len()
        + recovery.len()
        + data
            .disputes
            .iter()
            .map(|r| r.dispute_count())
            .sum::<usize>();
    let inbox = language.inbox();
    rsx! {
        if pending > 0 {
            h2 { "{copy.waiting}" small { class: "badge", "{pending}" } }
            div { class: "decision-cards",
                if product_count>0 {
                    button {class:"decision-card",onclick:move |_|navigate.call(WorkspaceView::Product),
                        Icon {view:WorkspaceView::Product}
                        span {strong {"{language.view(WorkspaceView::Product)}"} small {"{copy.waiting}"}}
                        span {aria_hidden:"true","→"}
                    }
                }
                for notice in recovery {
                    button { key: "{notice.target:?}", class: "decision-card", "data-recovery-overview": "{notice.target.run()}",
                        onclick: move |_| {
                            focus.write().decision = None;
                            navigate.call(WorkspaceView::Inbox);
                        },
                        Icon { view: WorkspaceView::Inbox }
                        span {
                            code { "{short(notice.target.run())} · {inbox.title}" }
                            strong { "{language.recovery_title(notice.target)}" }
                        }
                        span { aria_hidden: "true", "→" }
                    }
                }
                for review in &data.disputes {
                    {{
                        let run=review.candidate().run;
                        let title=language.inspection().decision;
                        rsx! {
                            button { key: "{review.job.id}", class: "decision-card",
                                onclick: move |_| {
                                    focus.write().decision = None;
                                    navigate.call(WorkspaceView::Inbox);
                                },
                                Icon { view: WorkspaceView::Inbox }
                                span {
                                    code { "{short(run)} · {inbox.title}" }
                                    strong { "{title}" }
                                    small { "{review.candidate().input.brief}" }
                                }
                                span { aria_hidden: "true", "→" }
                            }
                        }
                    }}
                }
                for entry in &data.stops {
                    {{
                        let stop = &entry.stop;
                        let id = stop.id;
                        let reason = if stop.task.is_some() { inbox.task_attempts } else { language.limit(stop.limit) };
                        rsx! {
                            button { key: "{id}", class: "decision-card", "data-budget": "{id}",
                                onclick: move |_| {
                                    focus.write().decision = None;
                                    navigate.call(WorkspaceView::Inbox);
                                },
                                Icon { view: WorkspaceView::Inbox }
                                span {
                                    code { "{short(stop.run)} · {inbox.title}" }
                                    strong { "{inbox.automatic_stop}" }
                                    small { "{reason} · {stop.used} / {stop.maximum}"
                                        if let Some(task) = &stop.task { " · {task}" }
                                        else if let Some(problem) = stop.problems.first() { " · {problem}" }
                                    }
                                }
                                span { aria_hidden: "true", "→" }
                            }
                        }
                    }}
                }
                for decision in &data.decisions {
                    {{
                        let run = decision.context.run;
                        let decision_id = decision.context.id;
                        let title = decision.question.as_ref().map_or(language.inbox().native, |q| &q.question);
                        rsx! {
                            button { key: "{decision_id}", class: "decision-card",
                                onclick: move |_| {
                                    focus.write().decision = Some(decision_id);
                                    navigate.call(WorkspaceView::Inbox);
                                },
                                Icon { view: WorkspaceView::Inbox }
                                span {
                                    code { "{short(run)} · {language.inbox().title}" }
                                    strong { "{title}" }
                                    small { "{decision.brief}" }
                                }
                                span { aria_hidden: "true", "→" }
                            }
                        }
                    }}
                }
            }
        }
        monitor::Monitor {language,discovery,navigate,refreshed}
        div { class: "overview-grid",
            div {
                h2 { "{copy.open}" small { class: "badge", "{open.len()}" } }
                div { class: "workspace-block",
                    if open.is_empty() { p { class: "quiet", "{copy.no_active}" } }
                    for entry in open {
                        {{
                            let id = entry.run;
                            rsx! {
                                RunButton { key: "{id}", language, selected: false, recovery:recovery.iter().any(|r|r.target.run()==id && !r.terminal), entry: entry.clone(), duration:data.durations.get(&entry.run).copied(),
                                    onclick: move |_| {
                                        focus.write().run = Some(id);
                                        navigate.call(WorkspaceView::Runs);
                                    }
                                }
                            }
                        }}
                    }
                }
                if !recent.is_empty() {
                    h2 { "{copy.recent}" }
                    for entry in recent {
                        {{
                            let id = entry.run;
                            rsx!{
                                button {class:"delivery-line", key:"{id}", onclick: move |_| {
                                    focus.write().run=Some(id);
                                    navigate.call(WorkspaceView::Changes);
                                },
                                    strong { "{entry.request.brief.as_deref().unwrap_or(language.workflow(entry.request.workflow))}" }
                                    span { class:"run-status status-{entry.status:?}", "{language.run_status(entry.status)}" }
                                    if let Some(url)=entry.evidence.as_ref().and_then(|e|e.draft.as_ref()) {code { "{url}" }}
                                }
                            }
                        }}
                    }
                }
            }
            div {
                h2 { "{language.catalog().repositories}" small { class: "badge", "{project.repositories.len()}" } }
                div { class: "workspace-block",
                    if project.repositories.is_empty() { p { class: "quiet", "{copy.no_repos}" } }
                    for repo in &project.repositories {
                        {{
                            let reg = &repo.registration;
                            rsx! {
                                div { key: "{repo.id}", class: "workspace-repo",
                                    match &reg.target {
                                        Target::Local(path) => rsx! {
                                            strong { title: "{path.display()}", "{path.file_name().unwrap_or_default().to_string_lossy()}" }
                                            catalog::Status { language, target: reg.target.clone() }
                                        },
                                        Target::T3(reference) => rsx! {
                                            strong { "{reference}" }
                                            small { "{copy.linked} · {language.catalog().reference_only}" }
                                        },
                                    }
                                    small { "{language.catalog().base} · {reg.base}" }
                                }
                            }
                        }}
                    }
                }
                button { class: "text-link", onclick: move |_| navigate.call(WorkspaceView::Projects),
                    "{language.catalog().details} →"
                }
            }
        }
    }
}

fn tasks(generation: &Generation) -> &[Task] {
    if let Some(plan) = generation.plan() {
        return &plan.tasks;
    }
    match &generation.state {
        State::NonExecutable { tasks, .. } => tasks,
        State::TaskQuestion { affected, .. } => std::slice::from_ref(affected.as_ref()),
        State::Clarified(resolution) => resolution.decision.task.as_slice(),
        _ => &[],
    }
}

impl Focus {
    fn select_task(&mut self, run: RunId, task: TaskId) {
        self.run = Some(run);
        self.task = Some((run, task));
    }

    fn choose_run<'a>(&self, entries: &'a [Entry]) -> Option<&'a Entry> {
        entries
            .iter()
            .find(|e| Some(e.run) == self.run)
            .or_else(|| entries.first())
    }

    fn choose_task<'a>(&self, run: RunId, tasks: &'a [Task]) -> Option<&'a Task> {
        tasks
            .iter()
            .find(|task| {
                self.task
                    .as_ref()
                    .is_some_and(|(owner, id)| *owner == run && id == &task.id)
            })
            .or_else(|| tasks.first())
    }
}

#[component]
fn Runs(
    language: Language,
    data: Snapshot,
    mut focus: Signal<Focus>,
    navigate: EventHandler<WorkspaceView>,
    discovery: Report,
) -> Element {
    let copy = language.workspace();
    let mut filter = use_signal(|| None::<Status>);
    let rows: Vec<_> = data
        .history
        .entries
        .iter()
        .filter(|entry| filter().is_none_or(|status| entry.status == status))
        .cloned()
        .collect();
    let selected = focus.read().choose_run(&rows);
    let plan = selected.and_then(|e| data.plans.iter().find(|g| g.input.run == e.run));
    let display = plan.and_then(|g| crate::reported::localized_plan(g, language));
    let nodes = display
        .as_ref()
        .map(|p| p.tasks.as_slice())
        .or_else(|| plan.map(tasks))
        .unwrap_or_default();
    let task = selected.and_then(|e| focus.read().choose_task(e.run, nodes));
    rsx! {
        div { class: "overview-grid",
            div {
                div { class: "workspace-block",
                    div {class:"status-filters", role:"group", aria_label:language.history().status,
                        for state in [None,Some(Status::Active),Some(Status::Waiting),Some(Status::Failed),Some(Status::Finished)] {
                            button { aria_pressed:filter()==state,onclick:move |_|filter.set(state),
                                {state.map(|s|language.run_status(s)).unwrap_or(language.history().all)}
                            }
                        }
                    }
                    if selected.is_none() { p { class: "quiet", if filter().is_some() {"{language.history().no_match}"} else {"{language.history().empty}"} } }
                    for entry in &rows {
                        {{
                            let id = entry.run;
                            rsx! {
                                RunButton { key: "{id}", language, entry: entry.clone(), duration:data.durations.get(&entry.run).copied(),
                                    selected: selected.is_some_and(|e| e.run == id),
                                    onclick: move |_| focus.write().run = Some(id)
                                }
                            }
                        }}
                    }
                }
                if let Some(entry) = selected {
                    h2 { "{copy.tasks}" }
                    if nodes.is_empty() {
                        if plan.is_some_and(|plan| plan.state.pending()) { p { "{copy.pending}" } }
                        else { p { "{copy.no_tasks}" } }
                    } else {

                        div { class: "run-tasks",
                            for (i,node) in nodes.iter().enumerate() {
                                {{
                                    let id = node.id.clone();
                                    let run = entry.run;
                                    let deps = node.dependencies.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
                                    rsx! {
                                        button { key: "{run}-{id}", aria_pressed: task == Some(node),
                                            onclick: move |_| {let mut selected=focus.write();selected.run=Some(run);selected.task=Some((run, id.clone()));},
                                            code { "{i+1:02} · {node.id}" }
                                            strong { "{node.title}" }
                                            if !deps.is_empty() { small { "{copy.depends} · {deps}" } }
                                        }
                                    }
                                }}
                            }
                        }
                    }
                }
            }
            if let Some(entry) = selected {
                div { class: "workspace-block run-inspector",
                    h2 { "{language.history().details}" }
                    code { "{entry.run}" }
                    small { "{language.workflow(entry.request.workflow)} · {language.run_status(entry.status)}" }
                    for selected in [entry.run] { crate::agents::Recorded {key:"{selected}",run:selected, language,planning:plan.filter(|g|g.plan().is_none_or(|p|p.repair.is_none())).map(|g|g.model)} }
                    if let Some(brief) = &entry.request.brief { p { "{brief}" } }
                    for criterion in &entry.request.criteria { p { "{criterion}" } }
                    if let Some(g)=plan {
                        {{
                            let id=g.input.run;
                            rsx! { button { id:"open-pipeline",class:"primary", onclick:move |_| {
                                focus.write().run=Some(id); navigate.call(WorkspaceView::Pipeline);
                            }, "{language.view(WorkspaceView::Pipeline)} →" } }
                        }}
                        {{
                            let id=g.input.run;
                            rsx! { button { id:"open-review", onclick:move |_|{
                                focus.write().run=Some(id); navigate.call(WorkspaceView::Review);
                            }, "{language.plan().review} →" } }
                        }}
                    }
                    if let Some(decision) = data.decisions.iter().find(|d| d.context.run == entry.run && d.task.as_ref().is_none_or(|t|Some(t)==task)) {
                        {{
                            let id = decision.context.id;
                            rsx! {
                                button { onclick: move |_| {
                                    focus.write().decision = Some(id);
                                    navigate.call(WorkspaceView::Inbox);
                                }, "{language.inbox().title} →" }
                            }
                        }}
                    }
                    if let Some(task) = task {
                        live::Summary {key:"{entry.run}",run:entry.run,task:task.id.clone(),language,discovery}
                        div { class: "task-detail", "data-task": "{task.id}", aria_live: "polite",
                            small { "{copy.selected} · {task.id}" }
                            h2 { "{task.title}" }
                            p { "{task.objective}" }
                            if !task.checks.is_empty() {
                                small { "{copy.checks}" }
                                for check in &task.checks { code { "{check.command}" } }
                            }
                        }
                    }
                    if let Some(settings) = &entry.settings {
                        small { "{language.history().policy} · {settings.revision} · {language.autonomy(settings.autonomy.value)}" }
                    }
                    button { class: "text-link", onclick: move |_| navigate.call(WorkspaceView::History),
                        "{language.history().history} →"
                    }
                }
            }
        }
    }
}
