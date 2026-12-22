use super::*;
use axiom_engine::{
    decisions::Question,
    planning::{Task, TaskId},
};

#[component]
pub(super) fn Inspector(
    language: Language,
    task: Task,
    execution: Option<crate::pipeline::Snapshot>,
    g: Generation,
    mut editing: Signal<bool>,
    disabled: bool,
    stale: bool,
    mut feedback: Signal<Option<Error>>,
    submit: EventHandler<Edit>,
) -> Element {
    let l = language.plan();
    let labels = language.inbox();
    let Some(w) = &g.workspace else {
        return rsx! {};
    };
    let Some(plan) = &w.plan else {
        return rsx! {};
    };

    let mut draft = use_signal(|| task.clone());
    let mut question = use_signal(String::new);
    let mut reason = use_signal(String::new);
    let mut toggle = move |id: TaskId, checked: bool| {
        draft.write().dependencies.retain(|d| *d != id);
        if checked {
            draft.write().dependencies.push(id);
        }
    };
    let id = task.id.clone();
    let original = task.clone();
    let worker = crate::agents::task_choice(language, &g, &task);
    let supplemental = plan.supplemental(&task.id) || plan.has_setup(&task.id);
    rsx! {
        div {class:"workspace-block plan-inspector","data-inspect":"{task.id}",
            div {
                small {"{language.graph_role(task.role)} · {task.id}"}
                h2 {"{task.title}"}
                p {"{task.objective}"}
                if !stale {
                    if let Some(mark)=plan.endorsements.get(&task.id) {
                        small {"{l.accepted} v{mark.revision.0}"}
                    } else {small {"{l.pending}"}}
                }
            }
            if let Some(view)=execution.as_ref() && let Some(s)=&view.schedule && let Some(t)=s.tasks.iter().find(|t|t.id==task.id) {
                div {class:"worker-record",
                    strong {"{view.eligibility.label(language,t.state)}"}
                    if axiom_engine::execution::writer(&task).is_some() {
                        p {"{language.workspace().local} · T3 Code · Codex"}
                        if let Some(record)=view.worker.as_ref() && t.operation.is_some() && t.operation==view.operation {
                            p {{language.model(match record.profile {
                                axiom_engine::clarification::Profile::LocalCodex=>Model::SolMedium,
                                axiom_engine::clarification::Profile::TerraHigh=>Model::TerraHigh,
                            })}}
                        } else {p {"{worker}"}}
                    } else {
                        p {{language.pipeline().local_suite}}
                    }
                    if t.operation.is_some() && t.operation==view.operation && let Some(record)=&view.integration {
                        if let axiom_infrastructure::integration::Phase::Conflict{repository,left,right}=&record.phase {
                            strong {role:"alert",{language.pipeline().conflict}}
                            small {"{repository}"}
                            code {"{left}"}
                            code {"{right}"}
                        }
                        if let Some(suite)=&record.suite {
                            if !suite.commands.is_empty() {
                                strong {{language.verification_stage(axiom_infrastructure::verification::Stage::Integrated)}}
                                if !suite.evidence.is_empty() && t.state!=axiom_engine::scheduler::TaskState::Succeeded {small {{language.pipeline().history}}}
                                for (repo,sha) in &suite.vector {
                                    small {"{repo}"}
                                    code {"{sha}"}
                                }
                                for (command,e) in suite.commands.iter().zip(&suite.evidence) {
                                    p {"{command.command}"}
                                    {check_evidence(language,e)}
                                }
                            }
                            if !suite.sources.is_empty(){
                                details {
                                    summary {{language.pipeline().prerequisites}}
                                    for sources in suite.sources.values() {
                                        for (id,source) in sources {
                                            small {"{id}"}
                                            code {"{source.candidate}"}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !t.requirements.resources.is_empty() {
                        small {{language.pipeline().resources} " · " {t.requirements.resources.iter().cloned().collect::<Vec<_>>().join(", ")}}
                    }
                    if t.operation.is_some() && t.operation==view.operation && let Some(run)=&view.worker {
                        code {"{run.branch}"}
                        small {"{language.implementation_messages().base_revision}"}
                        code {"{run.base}"}
                        if let Some(b)=&run.binding {small {"{language.implementation_messages().thread} · " {b.thread.to_string().chars().take(12).collect::<String>()}}}
                        if let Some(i)=&run.implementation {
                            if let Some(c)=&i.candidate {
                                small {"{language.implementation_messages().candidate}"}
                                code {"{c.sha}"}
                                details {summary {"{language.implementation_messages().diff} · {c.files.len()}"} pre {tabindex:"0","{c.diff}"}}
                            }
                            if let Some(e)=&i.evidence {
                                if t.state!=axiom_engine::scheduler::TaskState::Succeeded {strong {{language.pipeline().history}}}
                                {check_evidence(language,e)}
                            }
                        }
                    }
                }
            } else {
                div {
                    strong {"{l.projected}"}
                    if task.scopes.iter().all(|scope|scope.write.is_empty()) {
                        p {{language.pipeline().local_suite}}
                    } else if axiom_engine::execution::writer(&task).is_some(){
                        p {"{language.workspace().local} · T3 Code · Codex"}
                        p {"{worker}"}
                        small {"{l.billing}"}
                    } else {
                        small {{language.pipeline().adapter}}
                    }
                }
            }
            if editing() && !supplemental{
                div {class:"plan-form",
                    label {"{l.title}" input {id:"edit-task-title",disabled,value:"{draft.read().title}",oninput:move|e|draft.write().title=e.value()}}
                    label {"{l.objective}" textarea {rows:3,disabled,initial_value:"{draft.read().objective}",oninput:move|e|draft.write().objective=e.value()}}
                    label {"{labels.outputs}" textarea {rows:2,disabled,initial_value:task.outputs.join("\n"),oninput:move|e|draft.write().outputs=lines(&e.value())}}
                    strong {"{labels.dependencies}"}
                    for other in &plan.tasks {
                        if other.id!=task.id {
                            {{
                                let dep=other.id.clone();
                                rsx!{label {class:"plan-check",
                                    input {r#type:"checkbox","data-dependency":"{dep}",disabled,checked:draft.read().dependencies.contains(&dep),onchange:move|e|toggle(dep.clone(),e.checked())}
                                    "{other.title} · {other.id}"
                                }}
                            }}
                        }
                    }
                    small {"{l.changed}"}
                    if let Some(error @ Error::Invalid(_))=feedback.read().as_ref(){
                        p {id:"revision-error",role:"alert",class:"notice","{language.plan_error(error)}"}
                    }
                    button {class:"primary",id:"save-revision",disabled:disabled||*draft.read()==task,onclick:move |_|submit.call(Edit::Replace(draft.peek().clone())),"{l.save}"}
                    button {id:"cancel-revision",disabled,onclick:move |_|{feedback.set(None);draft.set(original.clone());editing.set(false);},"{language.catalog().cancel}"}
                }
            }else{
                div {
                    if task.dependencies.is_empty(){ small {"{language.graph().first}"} }
                    else {strong {"{labels.dependencies}"} for dep in &task.dependencies {code {"{dep}"}}}
                    strong {"{labels.outputs}"}
                    for output in &task.outputs {p {"{output}"}}
                    if !supplemental && plan.repair.is_none() && execution.as_ref().is_none_or(|s|s.schedule.is_none()) {
                        button {class:"text-link",id:"edit-task",disabled,onclick:move |_|editing.set(true),"{l.change} →"}
                    }
                }
            }
            div {
                strong {"{l.grants}"}
                for scope in &task.scopes{
                    if let Some(repo)=w.registrations.iter().find(|r|r.id==scope.repository){
                        p {"{repository_label(repo)} · {repo.registration.base}"}
                    }
                    code {"{labels.read} · " {scope.read.join(", ")}}
                    if !scope.write.is_empty(){code {"{labels.write} · " {scope.write.join(", ")}}}
                }
            }
            div {
                strong {"{labels.checks}"}
                for check in &task.checks{
                    if !plan.independent_control(&task.id,check) {
                        p {"#{check.criterion} · " {g.input.criteria.get(usize::from(check.criterion.get()-1)).cloned().unwrap_or_default()}}
                    }
                    if let Some(repo)=w.registrations.iter().find(|r|r.id==check.repository){
                        small {"{repository_label(repo)}"}
                    }
                    code {"{check.command}"}
                }
            }
            if !supplemental && plan.repair.is_none() && !editing() && plan.disposition!=Disposition::Declined && execution.as_ref().is_none_or(|s|s.schedule.is_none()){
                details {
                    summary {"{l.ask}"}
                    label {"{language.messages().decision}" textarea {rows:2,id:"ask-task",disabled,oninput:move |e|question.set(e.value())}}
                    label {"{l.reason}" textarea {rows:2,id:"ask-reason",disabled,oninput:move |e|reason.set(e.value())}}
                    button {disabled:disabled||!valid_input(&question.read())||!valid_input(&reason.read()),onclick:move |_|submit.call(Edit::Ask(id.clone(),Question{question:question(), reason:reason(), choices:vec![],recommended:None})),"{l.ask}"}
                }
            }
        }
    }
}

pub(crate) fn check_evidence(
    language: Language,
    e: &axiom_engine::implementation::Evidence,
) -> Element {
    let exit = e
        .exit
        .map_or_else(|| "—".to_owned(), |code| code.to_string());
    let label = format!(
        "{} {exit} · {} ms",
        language.implementation_messages().exit_code,
        e.duration_ms
    );
    if e.output.trim().is_empty() {
        return rsx! {p {"{label}"}};
    }
    let diagnostic = language.verification().diagnostic;
    rsx! {
        details {
            summary {"{label} · {diagnostic}"}
            pre {tabindex:"0", aria_label:diagnostic, "{e.output}"}
        }
    }
}
