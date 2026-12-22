use crate::{canvas::eligible, discovery::Report, messages::Language, profile_path};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    clarification::ProjectId,
    decisions::{Answer, Context, Decision, DecisionId, Error, Layout, Owner, Question},
    ids::RunId,
    inspection::Disposition,
    planning::Journal,
    quality::{Exhaustion, ProblemId, Resolution},
};
use axiom_infrastructure::{SqliteJournal, timeline::Disposition as ArchiveState};

use dioxus::prelude::*;

#[derive(Clone, PartialEq)]
pub(crate) struct RunTarget {
    pub project: ProjectId,
    pub run: RunId,
    pub task: Option<axiom_engine::planning::TaskId>,
}

async fn journal() -> Result<SqliteJournal, Error> {
    crate::lifecycle::epoch();
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

async fn decide(command: Command) -> Result<(), Error> {
    // A failed attach cannot have dispatched the answer. Preserve its draft.
    let client = crate::lifecycle::client()
        .await
        .map_err(|_| Error::Unavailable)?;
    match client.workflow(command).await {
        Ok(Reply::Decision(result)) => result,
        _ => Err(Error::Unconfirmed),
    }
}

#[component]
pub(crate) fn Inbox(
    language: Language,
    discovery: Report,
    project: Option<ProjectId>,
    initial: Option<DecisionId>,
    focus: Option<Signal<crate::workspace::Focus>>,
    open_run: EventHandler<RunTarget>,
) -> Element {
    let key = project.map(|p| p.to_string()).unwrap_or_default();
    rsx! { Queue { key: "{key}", language, discovery, project, initial, focus, open_run } }
}

fn active_question(rows: &[Decision], selected: Option<DecisionId>) -> Option<&Decision> {
    rows.iter()
        .find(|d| Some(d.context.id) == selected)
        .or_else(|| rows.first())
}

#[component]
fn Queue(
    language: Language,
    discovery: Report,
    project: Option<ProjectId>,
    initial: Option<DecisionId>,
    focus: Option<Signal<crate::workspace::Focus>>,
    open_run: EventHandler<RunTarget>,
) -> Element {
    let labels = language.inbox();
    let mut products = crate::product::use_pending(project);
    let mut recovery = crate::recovery::use_items(project);
    let mut verification = crate::pipeline::verification::use_inbox(project);
    let mut coverage = crate::pipeline::coverage::use_inbox(project);
    let mut items = use_resource(move || {
        crate::lifecycle::epoch();
        async move { journal().await?.inbox(project).await }
    });
    let mut archive = use_resource(move || {
        crate::lifecycle::epoch();
        crate::projection::archive(project)
    });
    let mut stops = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await?
                .budget_inbox(project)
                .await
                .map_err(|_| Error::Storage)
        }
    });
    let mut disputes = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await?
                .disputed_reviews(project)
                .await
                .map_err(|_| Error::Storage)
        }
    });
    let review_labels = language.inspection();
    let mut selected = use_signal(|| initial);
    use_effect(move || {
        let selected_id = *selected.peek();
        if let Some(Ok(rows)) = items.read().as_ref()
            && let Some(entry) = active_question(rows, selected_id)
        {
            let id = Some(entry.context.id);
            if *selected.peek() != id {
                selected.set(id);
            }
            if let Some(mut f) = focus
                && f.peek().decision != id
            {
                f.write().decision = id;
            }
        }
    });
    let mut feedback = use_signal(|| None);
    let mut busy = use_signal(|| false);
    let mut refresh = move || {
        archive.restart();
        disputes.restart();
        stops.restart();
        items.restart();
        recovery.restart();
        verification.restart();
        coverage.restart();
    };
    let mut submit = move |(context, answer): (Context, Option<Answer>)| {
        // A late event from a previously selected editor must never apply
        // its draft to the currently selected question.
        let current = items.peek();
        let displayed = current
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .and_then(|rows| active_question(rows, *selected.peek()));
        if *busy.peek() || displayed.map(|d| &d.context) != Some(&context) {
            return;
        }
        busy.set(true);
        feedback.set(None);
        spawn(async move {
            let answered = answer.is_some();
            let result = decide(Command::Decide(Box::new(context), answer))
                .await
                .map(|_| answered);
            busy.set(false);
            if result.is_ok()
                || result == Err(Error::Unconfirmed)
                || result.is_err_and(Error::expired)
            {
                items.clear();
                refresh();
            }
            feedback.set(Some(result));
        });
    };
    let mut answer_stop = move |(stop, resolution): (Exhaustion, Resolution)| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        feedback.set(None);
        spawn(async move {
            let result = decide(Command::Budget(stop, resolution)).await;
            busy.set(false);
            refresh();
            feedback.set(Some(result.map(|_| false)));
        });
    };
    let mut decide = move |(run, revision, key, confirm): (RunId, i64, ProblemId, bool)| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        feedback.set(None);
        spawn(async move {
            let result = decide(Command::Finding(run, revision, key, confirm)).await;
            busy.set(false);
            refresh();
            feedback.set(Some(result.map(|_| false)));
        });
    };
    let disputed = disputes.read();
    let pending = stops.read();
    let source = items.read();
    let recovering = recovery.read();
    let recovery_rows = recovering.as_ref().and_then(|r| r.as_ref().ok());
    let verification_source = verification.read();
    let verification_rows = verification_source.as_ref().and_then(|r| r.as_ref().ok());
    let coverage_source = coverage.read();
    let coverage_rows = coverage_source.as_ref().and_then(|r| r.as_ref().ok());
    let entries = source.as_ref().and_then(|r| r.as_ref().ok());
    let count = crate::product::pending_count(products)
        + entries.map_or(0, Vec::len)
        + recovery_rows.map_or(0, Vec::len)
        + coverage_rows.map_or(0, Vec::len)
        + verification_rows.map_or(0, |rows| {
            crate::pipeline::verification::pending_count(rows, project)
        })
        + disputed
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map_or(0, |rows| {
                rows.iter().map(|r| r.dispute_count()).sum::<usize>()
            })
        + pending
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map_or(0, Vec::len);
    let active = entries.and_then(|rows| active_question(rows, selected()));
    let disabled = busy();
    let cannot_submit = disabled
        || crate::lifecycle::status()
            .read()
            .as_ref()
            .is_none_or(|s| s.reconciling);
    rsx! {
        style { {include_str!("inbox.css")} }
        section { class: "inbox",
            div { class: "inbox-heading",
                h1 { "{labels.title} · {count}" }
                button { id: "refresh-inbox", disabled, onclick: move |_| {
                    feedback.set(None);
                    products.restart();
                    refresh();
                }, "{labels.refresh}" }
            }
            match feedback() {
                Some(Ok(true)) => rsx! { p { role: "status", class: "inbox-saved", "{labels.saved}" } },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.decision_error(error)}" } },
                _ => rsx! {},
            }
            match recovering.as_ref() {
                Some(Ok(rows)) => rsx! {
                    crate::recovery::Items { language, notices: rows.clone(), open_run }
                },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.decision_error(*error)}" } },
                None => rsx! {},
            }
            match verification_source.as_ref() {
                Some(Ok(rows)) => rsx! {
                    for row in rows {
                        crate::pipeline::verification::Panel {
                            key:"{row.run}-{row.sequence}-{row.operation:?}", language, view:row.clone(),
                            disabled:cannot_submit, discovery, open_run
                        }
                    }
                },
                Some(Err(error)) => rsx! { p { role:"alert", class:"notice", "{language.review_error(*error)}" } },
                None => rsx! {},
            }
            match coverage_source.as_ref() {
                Some(Ok(rows)) => rsx! {
                    for row in rows {
                        {{
                            let target = row.clone();
                            rsx! {
                                section { key:"{row.run}", class:"inbox-detail",
                                    div { class:"inbox-heading",
                                        strong { {crate::pipeline::coverage::title(language)} }
                                        code { "{labels.run} · {row.run}" }
                                    }
                                    p { {language.translated(
                                        "This run stopped. Open Pipeline to inspect its checks and recorded evidence.",
                                        "L’esecuzione si è fermata. Apri Pipeline per esaminare le verifiche e le evidenze registrate.",
                                    )} }
                                    button { class:"budget-run", disabled, onclick: move |_| open_run.call(target.clone()), "{labels.open_run}" }
                                }
                            }
                        }}
                    }
                },
                Some(Err(error)) => rsx! { p {role:"alert",class:"notice","{language.review_error(*error)}"} },
                None => rsx! {},
            }
            match disputed.as_ref() {
                Some(Ok(rows)) => rsx! {
                    for review in rows {
                        {{
                            let candidate=review.candidate();
                            let run=candidate.run;
                            let revision=review.revision;
                            rsx! {
                                section { class:"inbox-detail budget-decision", key:"{review.job.id}-{revision}",
                                    div {class:"inbox-heading",
                                        strong {class:"notice","{review_labels.title} · {language.finding_state(Disposition::Disputed)}"}
                                        code {"{labels.run} · {run}"}
                                    }
                                    strong { "{candidate.input.brief}" }
                                    code {"{labels.project} · {candidate.input.project}"}
                                    p {"{review_labels.decision}"}
                                    for f in review.findings.iter().filter(|f| f.disposition==Disposition::Disputed) {
                                        {{
                                            let accept=f.key.clone();
                                            let dismiss=f.key.clone();
                                            let target=RunTarget{project:candidate.input.project,run,task:Some(f.owner.clone())};
                                            rsx! {
                                                div { class:"inbox-finding", key:"{f.key}", role:"group", aria_label:"{f.path} · {f.description}",
                                                    strong { "{language.severity(f.severity)} · {f.path} · {f.description}" }
                                                    p { "{review_labels.impact} · {f.impact}" }
                                                    code { "{f.evidence}" }
                                                    code { "{f.repository} · SHA {f.sha}" }
                                                    code { "{review_labels.owner} · {f.owner} · {f.key}" }
                                                    if !candidate.plan.supplemental(&f.owner) && let Some(criterion)=f.criterion {
                                                        p { "#{criterion}" if let Some(text)=candidate.input.criteria.get(usize::from(criterion.saturating_sub(1))) { " · {text}" } }
                                                    }
                                                    if f.unmet { strong {class:"notice","{review_labels.unmet}"} }
                                                    div {class:"inbox-footer",
                                                        button {class:"budget-run", disabled, onclick: move |_| open_run.call(target.clone()), "{labels.open_run}" }
                                                        button {class:"primary",disabled:cannot_submit,onclick:move |_|decide((run,revision,accept.clone(),true)),"{review_labels.confirm}"}
                                                        if !f.unmet {
                                                            button {disabled:cannot_submit,onclick:move |_|decide((run,revision,dismiss.clone(),false)),"{review_labels.dismiss}"}
                                                        }
                                                    }
                                                }
                                            }
                                        }}
                                    }
                                }
                            }
                        }}
                    }
                },
                Some(Err(error)) => rsx! {p {role:"alert",class:"notice","{language.decision_error(*error)}"}},
                None => rsx! {},
            }
            match pending.as_ref() {
                Some(Ok(rows)) => rsx! {
                    for entry in rows {
                        {{
                            let stop = &entry.stop;
                            let id = stop.id;
                            let manual = stop.clone();
                            let halt = stop.clone();
                            let reason = if stop.task.is_some() { labels.task_attempts } else { language.limit(stop.limit) };
                            let target=RunTarget{project:entry.project,run:stop.run,task:stop.task.clone()};
                            rsx! {
                                section { key: "{id}", class: "inbox-detail budget-decision",
                                    div { class:"inbox-heading",
                                        strong { class:"notice", "{labels.automatic_stop}" }
                                        code { "{labels.run} · {stop.run}" }
                                    }
                                    if let Some(name) = &entry.project_name {
                                        div { class:"inbox-heading",
                                            strong { "{labels.project} · {name}" }
                                            button { class:"budget-run", disabled, onclick: move |_| open_run.call(target.clone()), "{labels.open_run}" }
                                        }
                                    } else {
                                        code { "{labels.project} · {entry.project}" }
                                    }
                                    if let Some(task) = &stop.task {
                                        code { "{labels.task} · {task}" }
                                    }
                                    strong { "{reason} · {stop.used} / {stop.maximum}" }
                                    for problem in &stop.problems { code { "{problem}" } }
                                    p { "{labels.budget_help}" }
                                    div { class:"inbox-footer",
                                        button { disabled:cannot_submit, onclick: move |_| answer_stop((halt.clone(), Resolution::Stop)), "{labels.stop_here}" }
                                        button { class:"primary", disabled:cannot_submit, onclick: move |_| answer_stop((manual.clone(), Resolution::Manual)), "{labels.manual} · {labels.suggested}" }
                                    }
                                }
                            }
                        }}
                    }
                },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.decision_error(*error)}" } },
                None => rsx! {},
            }
            crate::product::Decisions { language, products }
            match source.as_ref() {
                None => rsx! { p { role: "status", "{labels.loading}" } },
                Some(Err(error)) => rsx! { p { role: "alert", class: "notice", "{language.decision_error(*error)}" } },
                Some(Ok(rows)) if rows.is_empty() => rsx! {
                    if count == 0 && matches!(pending.as_ref(), Some(Ok(_))) && matches!(disputed.as_ref(), Some(Ok(_))) && recovery_rows.is_some() && verification_rows.is_some_and(Vec::is_empty) && coverage_rows.is_some_and(Vec::is_empty) {
                        p { role: "status", "{labels.empty}" }
                    }
                },
                Some(Ok(rows)) => rsx! {
                    div { class: "inbox-columns",
                        div { class: "inbox-list",
                            for entry in rows {
                                {{
                                    let id = entry.context.id;
                                    let owner = match &entry.context.owner {
                                        Owner::Planner => labels.planner.to_owned(),
                                        Owner::T3 {..} => "T3 Code".to_owned(),
                                        Owner::Task(task) => format!("{} · {task}",labels.task),
                                    };
                                    let run = entry.context.run.to_string();
                                    let title = entry.question.as_ref().map_or(labels.native, |q| &q.question);
                                    rsx! { button { key: "{id}", disabled, class:"inbox-item",
                                        aria_pressed: active.is_some_and(|d| d.context.id == id),
                                        onclick: move |_| { selected.set(Some(id)); if let Some(mut f)=focus {f.write().decision=Some(id);} feedback.set(None); },
                                        small { "{&run[..8]} · {owner}" }
                                        small {class:"notice","{language.live().priority}"}
                                        strong { "{title}" }
                                    } }
                                }}
                            }
                        }
                        if let Some(entry) = active {
                            {{
                                let context = entry.context.clone();
                                let id = context.id;
                                let revision = context.revision.0;
                                rsx! {
                                    section { class:"inbox-detail",
                                        div { class:"inbox-heading",
                                            small { class: "notice", "{labels.waiting}" }
                                            code { "{labels.plan} v{revision}" }
                                        }
                                        if let Some(question) = &entry.question {
                                            Editor { key: "{id}", question: question.clone(), language, disabled,
                                                submit: move |answer| submit((context.clone(), Some(answer))) }
                                        } else {
                                            Native { key: "{id}", context: context.clone(), language, discovery, disabled:cannot_submit,
                                                inspect: move |context| submit((context, None)) }
                                        }
                                        div {class:"inbox-footer",
                                            Original { entry: entry.clone(), language }
                                            Jump {key:"{id}",entry:entry.clone(),language,open_run,disabled}
                                        }
                                    }
                                }
                            }}
                        }
                    }
                }
            }
            match archive.read().as_ref(){
                Some(Ok(rows)) if !rows.is_empty()=>rsx!{
                    details {class:"inbox-archive",
                        summary {"{language.live().archive} · {rows.len()}"}
                        for (entry,disposition) in rows {
                            article {key:"{entry.context.id}",
                                small {class: if matches!(disposition, ArchiveState::Resolved|ArchiveState::Answered(_)) {"resolved"}else{"expired"},
                                    {match disposition {
                                        ArchiveState::Resolved|ArchiveState::Answered(_)=>language.live().resolved,
                                        ArchiveState::Expired=>language.live().expired,
                                        ArchiveState::Revised=>language.live().revised,
                                        ArchiveState::Interrupted=>language.live().interrupted,
                                    }}
                                }
                                code {"{labels.run} · {entry.context.run} · {labels.plan} v{entry.context.revision.0}"}
                                strong {"{entry.question.as_ref().map_or(labels.native,|q|&q.question)}"}
                                if let ArchiveState::Answered(answer)=disposition {
                                    strong {"{labels.answer}"}
                                    if let Some(choice)=answer.choice.and_then(|n| n.checked_sub(1)).and_then(|i| entry.question.as_ref()?.choices.get(usize::from(i))) {
                                        p {"{choice.label}"}
                                    }
                                    if !answer.text.is_empty() {p {"{answer.text}"}}
                                }
                                if let Some(head)=&entry.context.candidate {code {"SHA · {head}"}}
                                details {
                                    summary {"{labels.original}"}
                                    Source {entry:entry.clone(),language}
                                }
                            }
                        }
                    }
                },
                Some(Err(e))=>rsx!{p {role:"alert","{language.history_error(*e)}"}},
                _=>rsx!{},
            }
        }
    }
}

#[component]
fn Jump(
    entry: Decision,
    language: Language,
    open_run: EventHandler<RunTarget>,
    disabled: bool,
) -> Element {
    let id = entry.context.project;
    let assigned = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .ok()?
                .catalog()
                .await
                .ok()
                .map(|c| c.project(id).is_some())
        }
    });
    let target = RunTarget {
        project: entry.context.project,
        run: entry.context.run,
        task: entry.task.map(|t| t.id),
    };
    let label = if target.task.is_some() {
        language.live().open_task
    } else {
        language.inbox().open_run
    };
    rsx! {
        if matches!(assigned.read().as_ref(),Some(Some(true))) {
            button {class:"view-task text-link",disabled,onclick:move |_|open_run.call(target.clone()),"{label} →"}
        }else if matches!(assigned.read().as_ref(),Some(Some(false))){
            small {"{language.live().unassigned}"}
        }
    }
}

#[component]
fn Original(entry: Decision, language: Language) -> Element {
    let labels = language.inbox();
    let c = &entry.context;
    let title = if entry.task.is_some() {
        labels.view_task
    } else {
        labels.original
    };
    rsx! {
        button { id: "inbox-original", aria_haspopup: "dialog", aria_controls: "inbox-source",
            onclick: move |_| {
                dioxus_document::eval("document.getElementById('inbox-source').showModal()");
            },
            "{title}"
        }
        dialog { id: "inbox-source", class:"inbox-source", aria_labelledby:"inbox-source-title",
            div { class: "inbox-heading",
                h2 { id:"inbox-source-title", "{labels.plan} v{c.revision.0}" }
                button { id: "inbox-back", onclick: move |_| {
                    dioxus_document::eval("document.getElementById('inbox-source').close(); document.getElementById('inbox-original').focus()");
                }, "{labels.back}" }
            }
            Source {entry,language}
        }
    }
}

#[component]
fn Source(entry: Decision, language: Language) -> Element {
    let labels = language.inbox();
    let c = entry.context;
    rsx! {
            p { "{entry.brief}" }
            if let Some(task) = entry.task {
                h3 { "{task.title} · {task.id}" }
                p { "{task.objective}" }
                if !task.dependencies.is_empty() {
                    strong { "{labels.dependencies}" }
                    for dep in &task.dependencies { code { "{dep}" } }
                }
                for scope in &task.scopes {
                    code { "{scope.repository}" }
                    p { "{labels.read} · " {scope.read.join(", ")} }
                    if !scope.write.is_empty() { p { "{labels.write} · " {scope.write.join(", ")} } }
                }
                strong { "{labels.outputs}" }
                for output in &task.outputs { p { "{output}" } }
                strong { "{labels.checks}" }
                for check in &task.checks { code { "#{check.criterion} · {check.repository} · {check.command}" } }
            }
            strong { "{labels.criteria}" }
            for (index, criterion) in entry.criteria.iter().enumerate() {
                p { "#{index + 1} · {criterion}" }
            }
            if let Some(sha) = c.candidate { code { "SHA · {sha}" } }
            code { "{labels.project} · {c.project}" }
            code { "{language.messages().request} · {c.request}" }
            code { "{labels.run} · {c.run}" }
            code { "{labels.plan} · {c.id.plan}" }
    }
}

#[component]
fn Editor(
    question: Question,
    language: Language,
    disabled: bool,
    submit: EventHandler<Answer>,
) -> Element {
    let labels = language.inbox();
    let mut draft = use_signal(Answer::default);
    let ready = !disabled
        && crate::lifecycle::status()
            .read()
            .as_ref()
            .is_some_and(|s| !s.reconciling)
        && draft.read().valid(&question);
    rsx! {
        h2 { "{question.question}" }
        p { "{question.reason}" }
        if !question.choices.is_empty() {
            div { class:"inbox-choices", role: "radiogroup", aria_label: "{question.question}",
                for (i, option) in question.choices.iter().enumerate() {
                    {{
                        let choice = Some((i+1) as u8);
                        let checked = draft.read().choice == choice;
                        rsx! {
                            label { class: "inbox-choice", "data-selected": "{checked}",
                                if let Some(preview) = &option.preview {
                                    {{
                                        let (class, position) = match preview.layout {
                                            Layout::Row => ("inbox-preview", labels.row),
                                            Layout::Stack => ("inbox-preview stack", labels.stack),
                                        };
                                        rsx! {
                                            span { class, role:"group", aria_label:"{position}",
                                                for field in &preview.fields { span { "{field}" } }
                                            }

                                        }
                                    }}
                                }
                                span { class:"inbox-option-name",
                                    input { r#type:"radio", name:"decision-choice", checked, disabled,
                                        onchange: move |_| draft.write().choice = choice }
                                    strong { "{option.label}" }
                                    if question.recommended == choice { small { "{labels.suggested}" } }
                                }
                                span { "{option.consequence}" }
                            }
                        }
                    }}
                }
                label { class:"inbox-custom",
                    input { r#type:"radio", name:"decision-choice", checked: draft.read().choice.is_none(), disabled,
                        onchange: move |_| draft.write().choice = None }
                    "{labels.custom}"
                }
            }
        }
        label { r#for:"decision-answer", "{labels.answer}" }
        textarea { id:"decision-answer", rows:2, disabled,
            oninput: move |event| draft.write().text = event.value() }
        div { class:"inbox-footer",
            small { "{labels.help}" }
            button { id:"save-answer", class:"primary", disabled: !ready, onclick: move |_| {
                if ready { submit.call(draft.peek().clone()); }
            }, "{labels.save}" }
        }
    }
}

#[component]
fn Native(
    context: Context,
    language: Language,
    discovery: Report,
    disabled: bool,
    inspect: EventHandler<Context>,
) -> Element {
    let labels = language.inbox();
    let Owner::T3 {
        project,
        ref binding,
    } = context.owner
    else {
        return rsx! {};
    };
    let id = context.id.plan;
    let original = context.clone();
    let link = use_resource(move || {
        let available = eligible(discovery);
        let expected = original.clone();
        async move {
            let db = journal().await.ok()?;
            let g = db.generation(expected.run).await.ok()??;
            expected.current(&g).ok()?;
            let link = if available {
                match crate::lifecycle::submit(Command::PlanningLink(Box::new(expected.clone())))
                    .await
                {
                    Ok(Reply::PlanningLink(link)) => link,
                    _ => None,
                }
            } else {
                None
            };
            expected
                .current(&db.generation(expected.run).await.ok()??)
                .ok()?;
            Some((g.thread_title(), link))
        }
    });
    rsx! {
        h2 { "{labels.native}" }
        if let Some(Some((_,Some(url)))) = link.read().as_ref() {
            a { href: "{url}", rel:"noreferrer noopener", target:"_blank", "{labels.open}" }
        }
        p { "{labels.fallback}" }
        if let Some(Some((title,_)))=link.read().as_ref(){
            code { "{title}" }
        } else {
            code { "Axiom plan {id}" }
        }
        code { "{language.messages().project_id} · {project}" }
        code { "Thread · {binding.thread}" }
        button { class:"primary", disabled, onclick: move |_| inspect.call(context.clone()), "{labels.inspect}" }
    }
}
