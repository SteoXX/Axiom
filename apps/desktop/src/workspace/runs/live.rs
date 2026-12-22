//! Project and run are resolved against the current journal before loading
//! worker details. A previous task's operation must never label the next one.
use super::*;
use crate::{
    pipeline,
    plan_graph::{PlanGraph, Viewport},
    projection,
};
use axiom_engine::{planning::TaskId, scheduler::TaskState};

#[component]
pub(super) fn Summary(run: RunId, task: TaskId, language: Language, discovery: Report) -> Element {
    let snapshot = pipeline::use_snapshot(run, Some(task.clone()), discovery);
    rsx! {
        match snapshot.read().as_ref(){
            Some(Ok(view))=>rsx!{
                if let Some(schedule)=&view.schedule {
                    if let Some(t)=schedule.tasks.iter().find(|t|t.id==task){
                        strong {{view.eligibility.label(language,t.state)}}
                    }
                } else { small {"{language.workspace().proposed}"} }
            },
            Some(Err(e))=>rsx!{p {role:"alert","{language.schedule_error(*e)}"}},
            None=>rsx!{small {"{language.catalog().loading}"}},
        }
    }
}

#[component]
pub(super) fn Pipeline(
    language: Language,
    data: Snapshot,
    discovery: Report,
    mut focus: Signal<Focus>,
    viewport: Signal<Viewport>,
    current: WorkspaceView,
    navigate: EventHandler<WorkspaceView>,
    refresh: EventHandler<()>,
) -> Element {
    let labels = language.live();
    let entries = &data.history.entries;
    let selected = focus.read().choose_run(entries);
    let default_run = selected.map(|entry| entry.run);
    use_effect(use_reactive((&default_run,), move |(run,)| {
        if let Some(run) = run
            && focus.peek().run != Some(run)
        {
            focus.write().run = Some(run);
        }
    }));
    let picker = entries.iter().map(|entry| entry.run).collect::<Vec<_>>();
    rsx! {
        style {{include_str!("../../planning.css")}}
        div {class:"workspace-title",
            div {class:"live-heading",
                h1 {if let Some(title)=selected.and_then(|e|e.request.brief.as_deref()){
                    "{title}"
                }else{"{language.view(current)}"}}
                if let Some(entry)=selected {
                    div {class:"live-meta",
                        select {id:"run-switch",aria_label:labels.switch,
                            onchange:move|event|{
                                if let Ok(id)=RunId::parse(&event.value()) && picker.contains(&id) { focus.write().run=Some(id); }
                            },
                            for row in entries {
                                option {value:"{row.run}",selected:row.run==entry.run, "{short(row.run)} · {row.request.brief.as_deref().unwrap_or(language.workflow(row.request.workflow))}"}
                            }
                        }
                        span {class:"run-status status-{entry.status:?}", "{language.run_status(entry.status)}"}
                    }
                }
            }
            div { class:"plan-toolbar",
                if let Some(entry)=selected && data.plans.iter().any(|g|g.input.run==entry.run) {
                    {{
                        let run=entry.run;
                        rsx!{button {id:"open-review",onclick:move |_|{
                            focus.write().run=Some(run); navigate.call(WorkspaceView::Review);
                        },"{language.plan().review} →"}}
                    }}
                }
                button {id:"refresh-project",onclick:move |_|refresh.call(()),"{language.workspace().refresh}"}
            }
        }
        if matches!(*discovery.state().read(),UseResourceState::Ready) && !ready(discovery){p {class:"workspace-offline",role:"status","{language.workspace().offline}"}}
        if let Some(entry)=selected {
            {{
                let run=entry.run;
                let plan=data.plans.iter().find(|g|g.input.run==run);
                let decision=data.decisions.iter().find(|d|d.context.run==run);
                let stops=data.stops.iter().filter(|d|d.stop.run==run).map(|d|d.stop.task.clone())
                    .chain(data.disputes.iter().filter(|r| r.candidate().run==run)
                        .flat_map(|r| r.findings.iter())
                        .filter(|f| f.disposition==axiom_engine::inspection::Disposition::Disputed)
                        .map(|f|Some(f.owner.clone()))).collect::<Vec<_>>();
                rsx!{
                    if let Some(g)=plan {
                        crate::planning::automation::Receipt {key:"{run}",run,language,repair:g.plan().is_some_and(|p|p.repair.is_some())}
                    }
                    if let Some(g)=plan && !tasks(g).is_empty(){
                        Execution { key:"{run}", language, discovery, focus, viewport, generation:g.clone(), decision:decision.cloned(), stops,
                            seconds:data.durations.get(&run).copied(), changes:current==WorkspaceView::Changes, navigate }
                    } else {
                        div {class:"workspace-block run-inspector",
                            code {"{run}"}
                            if let Some(g)=plan {
                                p {"{language.inbox().plan} v{g.revision.0} · T3 Code · Codex · {language.model(g.model)}"}
                                if g.state.pending(){p {"{language.workspace().pending}"}}
                                {planning_thread(language,g)}
                            }
                            if let Some(d)=decision { DecisionLink {language, decision:d.clone(),focus,navigate} }
                            if let Some(e)=&entry.evidence {
                                strong {"{language.history().evidence}"}
                                code {"{e.head}"}
                                code {"{e.command}"}
                                p {if e.passed {"{language.history().passed}"}else{"{language.history().unverified}"}}
                                if let Some(url)=&e.draft {code {"{url}"}}
                            } else { p {"{language.workspace().no_tasks}"} }
                            button {class:"text-link",onclick:move |_|navigate.call(WorkspaceView::History),"{language.history().history} →"}
                        }
                    }
                }
            }}
        }else{p {"{language.history().empty}"}}
    }
}

fn planning_thread(language: Language, generation: &Generation) -> Element {
    let Some(binding) = &generation.binding else {
        return rsx! {};
    };
    rsx! {
        details {class:"thread-receipt",
            summary {{language.translated("Planning thread","Thread di pianificazione")}}
            code {"{generation.thread_title()}"}
            code {"{language.messages().project_id} · {generation.t3_project}"}
            code {"Thread · {binding.thread}"}
        }
    }
}

#[component]
fn DecisionLink(
    language: Language,
    decision: Decision,
    mut focus: Signal<Focus>,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let id = decision.context.id;
    rsx! {
        p {class:"notice","{decision.question.as_ref().map_or(language.inbox().native,|q|&q.question)}"}
        button {id:"review-decision",class:"primary",onclick:move |_|{
            focus.write().decision=Some(id);
            navigate.call(WorkspaceView::Inbox);
        },"{language.live().review} →"}
    }
}

#[component]
fn Execution(
    language: Language,
    discovery: Report,
    mut focus: Signal<Focus>,
    viewport: Signal<Viewport>,
    generation: Generation,
    decision: Option<Decision>,
    stops: Vec<Option<TaskId>>,
    seconds: Option<u64>,
    changes: bool,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let run = generation.input.run;
    let display = crate::reported::localized_plan(&generation, language);
    let nodes = display
        .as_ref()
        .map_or_else(|| tasks(&generation), |p| p.tasks.as_slice());
    let Some(task) = focus.read().choose_task(run, nodes) else {
        return rsx! {};
    };
    let id = task.id.clone();
    let execution = pipeline::use_snapshot(run, Some(id.clone()), discovery);
    let source = execution.read();
    let snapshot = source.as_ref().and_then(|r| r.as_ref().ok());
    let schedule = snapshot.and_then(|s| s.schedule.as_ref());
    let eligibility = snapshot.map(|s| s.eligibility).unwrap_or_default();
    let operation = schedule
        .and_then(|s| s.tasks.iter().find(|t| t.id == id))
        .and_then(|t| t.current_operation())
        .filter(|op| snapshot.is_some_and(|s| s.operation == Some(*op)));
    let mut selection = use_reactive((&id, &operation), |selection| selection);
    let details = use_resource(move || {
        crate::lifecycle::epoch();
        let (task, _) = selection();
        projection::details(run, task)
    });

    let controls = snapshot.map(|view| {
        let mut current = view.clone();
        if current.operation != operation {
            current.operation = None;
            current.worker = None;
            current.integration = None;
        }
        current
    });
    let owner = decision
        .as_ref()
        .and_then(|d| d.task.as_ref())
        .map(|t| t.id.clone());
    let visible = decision.filter(|_| owner.as_ref().is_none_or(|t| *t == id));
    let blocked = stops
        .iter()
        .any(|t| t.as_ref().is_none_or(|task| *task == id));
    let worker = controls.as_ref().and_then(|v| v.worker.as_ref());
    let scope = axiom_engine::execution::writer(task)
        .or_else(|| task.scopes.first())
        .and_then(|scope| {
            generation
                .workspace
                .as_ref()?
                .registrations
                .iter()
                .find(|r| r.id == scope.repository)
        });
    let target = scope.map(|r| match &r.registration.target {
        Target::Local(path) => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        Target::T3(reference) => reference.clone(),
    });
    let other = if changes {
        WorkspaceView::Pipeline
    } else {
        WorkspaceView::Changes
    };
    let counterpart = id.clone();
    rsx! {
        if let Some(Err(e))=source.as_ref(){p {role:"alert",class:"notice","{language.schedule_error(*e)}"}}
        if let Some(view)=controls.as_ref() && schedule.is_some() && !changes {
            pipeline::ScheduleControls {snapshot:view.clone(), language,discovery}
        }
        if snapshot.is_some() && schedule.is_none() {small {class:"proposed","{language.workspace().proposed}"}}
        div {class:if changes {"live-layout changes-layout"}else{"live-layout"},
            div {class:"live-stage",
                if changes {
                    label {class:"task-picker","{language.inbox().task}"
                        select {aria_label:language.inbox().task,onchange:move|event|{
                            if let Ok(task)=TaskId::try_from(event.value()){
                                focus.write().select_task(run,task);
                            }
                        },
                            for node in nodes {option {value:"{node.id}",selected:node.id==id,"{node.id} · {node.title}"}}
                        }
                    }
                    for selected in [id.clone()] {Changes {key:"{run}-{selected}-{operation:?}",language,details,operation}}
                }else{
                    PlanGraph {language,viewport,tasks:nodes.to_vec(),schedule:schedule.cloned(),eligibility,selected:id.clone(),waiting:owner.into_iter().chain(stops.iter().flatten().cloned()).collect::<Vec<_>>(),
                        onselect:move|task|{focus.write().select_task(run,task);}}
                }
                div {class:"live-footer",
                    if let Some(repo)=target && let Some(reg)=scope {span {"{repo} / {reg.registration.base}"}}
                    if let Some(worker)=worker {code {title:"{worker.base}", "{language.implementation_messages().base_revision} {worker.base.chars().take(8).collect::<String>()}"}}
                    code {title:language.live().duration,"{elapsed(seconds,language)}"}
                }
            }
            div {class:"workspace-block run-inspector live-inspector","data-task":"{id}",
                div {aria_live:"polite",
                    small {class:"eyebrow","{language.inbox().task} / {id}"}
                    h2 {"{task.title}"}
                    if visible.is_some()||blocked {strong {class:"notice","{language.inbox().waiting}"}}
                    else if let Some(t)=schedule.and_then(|s|s.tasks.iter().find(|t|t.id==id)){
                        strong {{eligibility.label(language,t.state)}}
                    }else if matches!(source.as_ref(),Some(Ok(_))) {strong {"{language.live().proposed}"}}
                    p {"{task.objective}"}
                }
                if let Some(d)=visible {
                    DecisionLink {language,decision:d,focus,navigate}
                }else if blocked {
                    button {class:"primary",onclick:move |_|{focus.write().decision=None;navigate.call(WorkspaceView::Inbox);},"{language.live().review} →"}
                }
                button {class:"text-link",onclick:move |_|{
                    focus.write().select_task(run,counterpart.clone());
                    navigate.call(other);
                },"{language.view(other)} →"}
                {planning_thread(language,&generation)}
                crate::agents::Recorded {key:"{run}",run,language,planning:Some(generation.model)}
                for selected in [task] {Facts {key:"{run}-{selected.id}-{operation:?}",language,details,task:selected.clone(),
                    controls:selected.checks.iter().map(|c|generation.plan().is_some_and(|p|p.independent_control(&selected.id,c))).collect::<Vec<_>>(),
                    view:controls.clone(),scheduled:schedule.is_some(),linked:scope.is_some_and(|s|matches!(s.registration.target,Target::T3(_)))}}
            }
        }
        if changes && let Some(view)=controls.as_ref() && schedule.is_some(){
            pipeline::Controls {g:generation.clone(),snapshot:view.clone(),language,discovery,disabled:false}
        }
    }
}

// A resource retains its previous value while the next selection loads.
// Only a positively identified grant may contribute files, timings or events.
fn matches_selection(
    selected: Option<axiom_engine::ids::OperationId>,
    data: &projection::Details,
) -> bool {
    selected.is_some() && selected == data.operation
}

type Details = Resource<Result<projection::Details, Error>>;

#[component]
fn Changes(
    language: Language,
    details: Details,
    operation: Option<axiom_engine::ids::OperationId>,
) -> Element {
    let labels = language.implementation_messages();
    rsx! {
        div {class:"changes-body",
            match details.read().as_ref(){
                None=>rsx!{small {"{language.catalog().loading}"}},
                Some(Err(error))=>rsx!{p {role:"alert","{language.history_error(*error)}"}},
                Some(Ok(data)) if data.operation!=operation =>rsx!{small {"{language.catalog().loading}"}},
                Some(Ok(data))=>rsx!{
                    if data.files.is_empty() && data.diff.is_none(){p {"{language.live().no_changes}"}}
                    else{
                        h2 {"{labels.changed_files}"}
                        for file in &data.files{code {"{file}"}}
                        if let Some(patch)=&data.diff{
                            pre {tabindex:"0",aria_label:labels.diff,"{patch}"}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Facts(
    language: Language,
    details: Details,
    controls: Vec<bool>,
    task: Task,
    view: Option<pipeline::Snapshot>,
    scheduled: bool,
    linked: bool,
) -> Element {
    let l = language.live();
    let checks = language.implementation_messages();
    let source = details.read();

    let scheduled_task = view
        .as_ref()
        .and_then(|v| v.schedule.as_ref()?.tasks.iter().find(|t| t.id == task.id));
    let status = scheduled_task.map(|t| t.state);
    let meta = source
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .filter(|data| matches_selection(view.as_ref().and_then(|v| v.operation), data));
    let worker = view.as_ref().and_then(|v| v.worker.as_ref());
    let suite = view
        .as_ref()
        .and_then(|v| v.integration.as_ref()?.suite.as_ref());
    let writer =
        worker.is_some() || (scheduled && axiom_engine::execution::writer(&task).is_some());
    let machine = if linked || matches!(task.target, axiom_engine::linked::Target::Linked(_)) {
        language.workspace().linked
    } else {
        language.workspace().local
    };
    let provider = if writer {
        "T3 Code · Codex"
    } else if scheduled {
        language.pipeline().local_suite
    } else {
        l.unknown
    };
    let unknown = l.unknown;
    let findings = view
        .as_ref()
        .and_then(|v| v.review.as_ref()?.current.as_ref())
        .map(|r| {
            r.findings
                .iter()
                .filter(|f| f.owner == task.id)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    rsx! {
        details {class:"thread-receipt task-evidence",
            summary {"{language.history().evidence} · {language.workspace().checks}"}
            div {class:"fact-section",
                small {"{language.inbox().outputs}"}
                for output in &task.outputs {p {"{output}"}}
                small {"{language.workspace().checks}"}
                for (check,control) in task.checks.iter().zip(&controls) {code {if !*control {"#{check.criterion} · "} "{check.command}"}}
                small {"{language.history().evidence}"}
                if status!=Some(TaskState::Succeeded) && (worker.is_some()||suite.is_some()){strong {class:"notice","{language.history().unverified}"}}
                if let Some(e)=worker.and_then(|w|w.implementation.as_ref()?.evidence.as_ref()) {
                    strong {{language.verification_stage(axiom_infrastructure::verification::Stage::TaskCheck)}}
                    {crate::planning::check_evidence(language,e)}
                }else if suite.is_none(){p {"{l.unavailable}"}}
                if let Some(s)=suite {
                    if !s.commands.is_empty() {
                        strong {{language.verification_stage(axiom_infrastructure::verification::Stage::Integrated)}}
                    }
                    for (repo,sha) in &s.vector {code {"{repo} · {sha}"}}
                    for (command,e) in s.commands.iter().zip(&s.evidence){
                        code {"{command.command}"}
                        {crate::planning::check_evidence(language,e)}
                    }
                }
            }
        }
        if let Some(binding)=worker.and_then(|w|w.binding.as_ref()) {
            details {class:"thread-receipt",
                summary {{language.translated("Worker thread","Thread di sviluppo")}}
                code {"{language.messages().project_id} · {binding.project}"}
                code {"Thread · {binding.thread}"}
            }
        }
        details {class:"thread-receipt",
            summary {{language.translated("Agent, usage and dependencies","Agente, utilizzo e dipendenze")}}
            dl {
                dt {"{l.agent}"} dd {"{language.graph_role(task.role)}"}
                dt {"{l.machine}"} dd {"{machine}"}
                dt {"{l.provider}"} dd {"{provider}"}
                if writer {dt {"{l.profile}"} dd {
                    if let Some(worker)=worker {
                        {language.model(match worker.profile {
                            axiom_engine::clarification::Profile::LocalCodex=>axiom_engine::planning::Model::SolMedium,
                            axiom_engine::clarification::Profile::TerraHigh=>axiom_engine::planning::Model::TerraHigh,
                        })}
                    }else{"{unknown}"}
                }}
                else if !scheduled {dt {"{l.model}"} dd {"{unknown}"} dt {"{l.effort}"} dd {"{unknown}"}}
                dt {"{l.usage}"} dd {"{unknown}"}
                dt {"{l.cost}"} dd {"{unknown}"}
                dt {"{l.attempts}"} dd {if let Some(t)=scheduled_task {"{t.attempts}"}else if let Some(d)=meta && d.attempts>0 {"{d.attempts}"}else{"{unknown}"}}
                dt {"{l.duration}"} dd {code {"{elapsed(meta.and_then(|d|d.seconds),language)}"}}
                dt {"{language.workspace().depends}"} dd {
                    if task.dependencies.is_empty() {"{language.graph().first}"}
                    else {{task.dependencies.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")}}
                }
            }
        }
        if let Some(Err(error))=source.as_ref(){p {role:"alert","{language.history_error(*error)}"}}
        if let Some(w)=worker {
            div {class:"fact-section",
                small {"{checks.branch}"} code {"{w.branch}"}
                small {"{l.worktree}"} code {"{w.path.display()}"}
                small {"{checks.base_revision}"} code {"{w.base}"}
                if let Some(c)=w.implementation.as_ref().and_then(|i|i.candidate.as_ref()) {
                    small {"{checks.candidate}"} code {"{c.sha}"}
                }
            }
        }
        if let Some(d)=meta && !d.files.is_empty(){
            div {class:"fact-section",
                small {"{checks.changed_files}"}
                for file in &d.files {code {"{file}"}}
            }
        }
        if !findings.is_empty(){
            div {class:"fact-section",
                small {"{language.inspection().findings}"}
                for f in findings {
                    strong {"{language.severity(f.severity)} · {language.finding_state(f.disposition)}"}
                    p {"{f.description}"}
                    code {"{f.path} · {f.sha}"}
                }
            }
        }
        if let Some(d)=meta && !d.events.is_empty(){
            div {class:"fact-section",
                small {"{l.events}"}
                for (time,kind) in &d.events {code {"{time} UTC · {language.activity(kind)}"}}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::ids::OperationId;

    #[test]
    fn retained_sibling_details_require_the_selected_grant() {
        let first = OperationId::new();
        let data = projection::Details {
            operation: Some(first),
            files: vec!["a.rs".into()],
            ..Default::default()
        };
        assert!(!matches_selection(None, &data));
        assert!(!matches_selection(Some(OperationId::new()), &data));
        assert!(matches_selection(Some(first), &data));
        assert!(!matches_selection(None, &projection::Details::default()));
    }
}
