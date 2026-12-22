//! Canvas submits one explicit action. The background owner follows its receipt.
use super::Driver;
use crate::{
    canvas::{eligible, spawn_for_tool},
    discovery::Report,
    messages::Language,
};
use axiom_engine::{
    feature::Error, history::Status, ids::RunId, quality::RepairBudget, scheduler::Schedule,
};
use axiom_infrastructure::{
    SqliteJournal,
    inspection::{Limits, Review, Stage},
};

use dioxus::prelude::*;

#[derive(Clone, PartialEq)]
pub(crate) struct View {
    pub(crate) current: Option<Review>,
    pub(crate) budget: RepairBudget,
    pub(crate) limits: Limits,
}

impl View {
    pub(super) async fn load(db: &SqliteJournal, run: RunId) -> Result<Self, Error> {
        Ok(Self {
            current: db.review(run).await?,
            budget: db.repair_budget(run).await.map_err(|_| Error::Storage)?,
            limits: db.review_limits(run).await?,
        })
    }
}

use axiom_background::workflows::{
    Command,
    review::{Action, Request},
};
fn dispatch(mut driver: Signal<Driver>, discovery: Report, request: Request, action: Action) {
    let run = request.run;
    if !driver.write().reviewing.insert(run) {
        return;
    }
    driver.write().review_failures.remove(&run);
    let available = action == Action::Checks || eligible(discovery);
    spawn_for_tool(driver, async move {
        let result = if available {
            crate::lifecycle::effect(Command::Review(request, action)).await
        } else {
            Err(Error::Provider(
                axiom_engine::clarification::Error::Unavailable,
            ))
        };
        let mut state = driver.write();
        if let Err(error) = result {
            state.review_failures.insert(run, error);
        }
        state.reviewing.remove(&run);
        state.revision += 1;
    });
}

#[component]
pub(super) fn Panel(
    schedule: Schedule,
    eligibility: super::Eligibility,
    view: View,
    reviewer: &'static str,
    worker: &'static str,
    language: Language,
    discovery: Report,
    disabled: bool,
) -> Element {
    let driver = use_context::<Signal<Driver>>();
    let run = schedule.run;
    let busy = driver.read().reviewing.contains(&run);
    let error = driver.read().review_failures.get(&run).copied();
    let checks_disabled = disabled || busy;
    let disabled = checks_disabled || !crate::workspace::ready(discovery);
    let l = language.inspection();
    let current = view.current.as_ref();
    let done = schedule.status() == Status::Finished;
    let fresh = current.is_some_and(|r| r.candidate().sequence == schedule.sequence);
    let start = done && current.is_none_or(|r| r.can_start(schedule.sequence));
    let request = Request {
        run,
        sequence: schedule.sequence,
        revision: current.map(|r| r.revision),
        limits: view.limits,
    };
    let send = EventHandler::new(move |action| dispatch(driver, discovery, request, action));
    if !done && current.is_none() && schedule.derived.is_empty() && error.is_none() {
        return rsx! {};
    }
    rsx! {
        section { class:"review-panel", id:"candidate-review", aria_label:l.title,
            div{class:"review-heading",
                strong{ "{l.title}" }
                span {role:"status", id:"review-status",
                    if busy && let Some(r)=current { "{language.review_stage(r.stage)} · {l.checking}" }
                    else if busy { "{l.checking}" }
                    else if start && current.is_none_or(|r|r.stage!=Stage::Unsent) { "{l.ready}" }
                    else if let Some(r)=current {
                        if !fresh && r.stage!=Stage::Repairing && !r.pending() { "{l.previous} · " }
                        "{language.review_stage(r.stage)}"
                        if fresh && r.clear() { " · " b{class:"review-clear","{l.clear}"} }
                        else if fresh && r.report.is_some() && r.findings.iter().any(|f| f.blocking()) { " · " b{class:"notice","{l.blocked}"} }
                    }
                    else { "{language.pipeline().local_suite}" }
                }
            }
            div {class:"review-heading review-budget",
                span { "{l.cycles} · {view.budget.cycles} / {view.limits.cycles}" }
                span { "{l.attempts} · {view.limits.attempts}" }
            }
            if let Some(error)=error { p {role:"alert",class:"notice","{language.review_error(error)}"} }
            for task in schedule.tasks.iter().filter(|t|schedule.derived.contains_key(&t.id)){
                if let Some(owner)=schedule.derived.get(&task.id) {
                    small { "{task.id} · {l.owner} {owner} · {eligibility.label(language,task.state)}" }
                }
            }
            if start || current.is_some_and(|r| fresh && r.repairable()) {
                small {"{l.review} · {reviewer} / {l.repair} · {worker}"}
            }
            if start {
                if current.is_none() {
                    div {class:"plan-actions",
                        button {id:"verify-delivery",disabled:checks_disabled,onclick:move |_|send.call(Action::Checks),"{l.checks_only}"}
                        small {"{l.checks_help}"}
                    }
                }
                small { "{l.instructions}" }
                div {class:"plan-actions",
                    button {id:"review-only",disabled,onclick:move |_|send.call(Action::Only),"{l.review}"}
                    button {id:"review-repair",class:"primary",disabled,onclick:move |_|send.call(Action::Automatic),"{l.automatic}"}
                }
            }
            if let Some(r)=current {
                if r.pending() || (fresh && done && r.can_inspect()){
                    div {class:"plan-actions",
                        button {id:"inspect-review", disabled, onclick:move |_|send.call(Action::Inspect),"{l.inspect}"}
                    }
                } else if fresh && r.disputed() {
                    p {class:"notice","{l.dispute}"}
                } else if fresh && r.repairable() && done {
                    div {class:"plan-actions",
                        small {"{l.batch}"}
                        button {id:"repair-review",class:"primary",disabled,onclick:move |_|send.call(Action::Repair),"{l.repair}"}
                    }
                }
                details { id:"review-evidence",
                    summary {
                        if !fresh { "{l.previous} · " }
                        "{l.evidence} · {language.inbox().checks} {r.candidate().checks.len()} · {l.findings} {r.findings.len()}"
                    }
                    code {"{r.job.title()}"}
                    if let Some(b)=&r.binding { code {"T3 · {b.thread} · {b.turn.0}"} }
                    for (repository,sha) in &r.candidate().vector {
                        code {"{repository} · SHA {sha}"}
                    }
                    if let Some(ctx)=&r.job.context {
                        p { strong { "{l.coverage} · {ctx.files.len()} {l.files}" }
                            " · {l.input} {ctx.input_bytes} B · Git {ctx.patch_bytes} B"
                        }
                        for file in &ctx.files {
                            code { "#{file.id} · {file.repository} · {file.path} · {l.owner} {file.owner}" }
                        }
                    }
                    if let Some(report)=&r.report{
                        if let Some(coverage)=&report.coverage {
                            p { strong { "{l.integrated} · " } "{coverage.integration}" }
                        }
                        for decision in &report.criteria {
                            p { strong {"#{decision.criterion} · " if decision.met {"{l.met}"} else {"{l.unmet}"} }
                                if let Some(text)=r.candidate().input.criteria.get(usize::from(decision.criterion.saturating_sub(1))) { " · {text}" }
                                code {"{decision.evidence}"}
                            }
                        }
                    }
                    for result in &r.candidate().checks {
                        div {class:"review-row",
                            strong {
                                if !r.candidate().plan.independent_control(&result.owner,&result.check) { "#{result.check.criterion} · " }
                                "{result.owner} · {l.exit} {result.exit} · {result.duration_ms} ms"
                            }
                            code {"{result.check.repository} · {result.check.command}"}
                            for (repository,sha) in &result.vector { code {"{repository} · SHA {sha}"} }
                        }
                    }
                }
                for (i,f) in r.findings.iter().enumerate() {
                    details {class:"review-row", key:"{f.key}-{i}",
                        summary {
                            if !fresh || r.report.is_none() {"{l.previous} · "}
                            "{language.severity(f.severity)} · {language.finding_state(f.disposition)} · {f.path} · {f.description}"
                            if f.severity==axiom_engine::inspection::Severity::Critical {
                                strong {class:"notice"," · {l.impact} · {f.impact}"}
                            }
                        }
                        if !r.candidate().plan.supplemental(&f.owner) && let Some(criterion)=f.criterion {
                            strong { "#{criterion}" if f.unmet {" · {l.unmet}"} }
                        }
                        p {"{l.impact} · {f.impact}"}
                        code {"{f.evidence}"}
                        code {"{f.repository} · SHA {f.sha}"}
                        code {"{l.owner} · {f.owner} · {f.key}"}
                        small {"{l.attempts} · {view.budget.attempts.get(&f.key).copied().unwrap_or_default()} / {view.limits.attempts}"}
                    }
                }
            }
        }
    }
}
