//! Only a Canvas action can start or continue review. Automatic repair
//! authority lives in that one action and expires on interruption.
use super::{Driver, open, wake_workers};
use crate::{
    canvas::{launcher, spawn_for_tool},
    discovery::Report,
    messages::Language,
};
use axiom_engine::{
    clarification::Error as ProviderError,
    feature::Error,
    history::Status,
    ids::{RequestId, RunId},
    quality::RepairBudget,
    scheduler::{Provider, Schedule, State},
};
use axiom_infrastructure::{
    SqliteJournal,
    inspection::{Consent, Limits, Review, Stage},
};
use axiom_providers::LocalCli;
use dioxus::prelude::*;
use std::time::Duration;

#[derive(Clone, PartialEq)]
pub(super) struct View {
    pub(super) current: Option<Review>,
    budget: RepairBudget,
    limits: Limits,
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

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Checks,
    Only,
    Automatic,
    Inspect,
    Repair,
}

#[derive(Clone, Copy)]
struct Request {
    run: RunId,
    sequence: i64,
    revision: Option<i64>,
    limits: Limits,
}

fn dispatch(mut driver: Signal<Driver>, discovery: Report, request: Request, action: Action) {
    let run = request.run;
    if !driver.write().reviewing.insert(run) {
        return;
    }
    driver.write().review_failures.remove(&run);
    let cli = launcher(discovery);
    spawn_for_tool(driver, async move {
        let result = async {
            let cli = cli.ok_or(ProviderError::Unavailable)?;
            let db = open().await.map_err(|_| Error::Storage)?;
            drive(&db, &cli, driver, request, action).await
        }
        .await;
        let mut state = driver.write();
        if let Err(error) = result {
            state.review_failures.insert(run, error);
        }
        state.reviewing.remove(&run);
        state.revision += 1;
    });
}

async fn schedule(db: &SqliteJournal, run: RunId) -> Result<Schedule, Error> {
    db.schedule(run, &Provider::default())
        .await
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Stale)
}

fn batch_finished(prior: i64, sequence: i64, status: Status, working: bool) -> Result<bool, Error> {
    if sequence <= prior {
        return Err(Error::Stale);
    }
    if status == Status::Finished {
        return Ok(true);
    }
    if !working || status == Status::Failed {
        return Err(Error::Uncertain);
    }
    Ok(false)
}

// The normal scheduler owns starts and inspections, including other projects.
// Follow only this run. Pausing, a lost result or timing out ends the loop.
async fn finish_batch(
    db: &SqliteJournal,
    cli: &LocalCli,
    mut driver: Signal<Driver>,
    run: RunId,
    prior: i64,
) -> Result<i64, Error> {
    driver.write().revision += 1;
    wake_workers(db.clone(), cli.worker(), driver, run);
    for _ in 0..150 {
        // A newly admitted lease starts with unknown=true until the
        // first worker observation. Do not interrupt a launch in progress.
        let working = driver.peek().working;
        let current = schedule(db, run).await?;
        if current.derived.is_empty() || current.state != State::Running {
            return Err(Error::Stale);
        }
        if batch_finished(prior, current.sequence, current.status(), working)? {
            return Ok(current.sequence);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(Error::Uncertain)
}

async fn drive(
    db: &SqliteJournal,
    cli: &LocalCli,
    mut driver: Signal<Driver>,
    request: Request,
    action: Action,
) -> Result<(), Error> {
    let Request {
        run,
        mut sequence,
        mut revision,
        limits,
    } = request;
    if db.review(run).await?.map(|r| r.revision) != revision {
        return Err(Error::Stale);
    }
    if action == Action::Inspect {
        db.inspect_review_at(run, cli, RequestId::new(), revision.ok_or(Error::Stale)?)
            .await?;
        return Ok(());
    }
    if schedule(db, run).await?.sequence != sequence || db.review_limits(run).await? != limits {
        return Err(Error::Stale);
    }
    if action == Action::Checks {
        if db
            .verify_delivery_at(
                run,
                Consent {
                    request: RequestId::new(),
                    sequence,
                    revision,
                    limits,
                },
            )
            .await?
        {
            finish_batch(db, cli, driver, run, sequence).await?;
        }
        return Ok(());
    }
    if action == Action::Repair {
        let batch = db
            .repair_review_at(RequestId::new(), run, revision.ok_or(Error::Stale)?, limits)
            .await?;
        if batch.stage != Stage::Repairing {
            return Ok(());
        }
        revision = Some(batch.revision);
        sequence = finish_batch(db, cli, driver, run, sequence).await?;
    }
    // One initial review and at most one re-review per granted cycle.
    // The journal also checks live limits and attempts for every problem.
    for _ in 0..=limits.cycles {
        let mut checks_queued = false;
        let mut review = loop {
            let current = schedule(db, run).await?;
            if current.sequence != sequence
                || current.status() != Status::Finished
                || db.review(run).await?.map(|r| r.revision) != revision
            {
                return Err(Error::Stale);
            }
            if let Some(review) = db
                .start_review_at(
                    run,
                    cli,
                    Consent {
                        request: RequestId::new(),
                        sequence,
                        revision,
                        limits,
                    },
                )
                .await?
            {
                break review;
            }
            if checks_queued {
                return Err(Error::InvalidCandidate);
            }
            checks_queued = true;
            sequence = finish_batch(db, cli, driver, run, sequence).await?;
        };
        driver.write().revision += 1;
        let operation = review.job.id;
        for _ in 0..90 {
            if !review.pending() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            review = db
                .inspect_review_at(run, cli, RequestId::new(), review.revision)
                .await?;
            if review.job.id != operation || review.candidate().sequence != sequence {
                return Err(Error::Stale);
            }
        }
        if action != Action::Automatic || !review.repairable() {
            return Ok(());
        }
        if db.review_limits(run).await? != limits {
            return Err(Error::Stale);
        }
        let batch = db
            .repair_review_at(RequestId::new(), run, review.revision, limits)
            .await?;
        if batch.stage != Stage::Repairing {
            return Ok(());
        }
        revision = Some(batch.revision);
        sequence = finish_batch(db, cli, driver, run, sequence).await?;
    }
    Ok(())
}

#[component]
pub(super) fn Panel(
    schedule: Schedule,
    view: View,
    language: Language,
    discovery: Report,
    disabled: bool,
) -> Element {
    let driver = use_context::<Signal<Driver>>();
    let run = schedule.run;
    let busy = driver.read().reviewing.contains(&run);
    let error = driver.read().review_failures.get(&run).copied();
    let disabled = disabled || busy;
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
                    small { "{task.id} · {l.owner} {owner} · {super::label(language,task.state)}" }
                }
            }
            if start {
                if current.is_none() {
                    div {class:"plan-actions",
                        button {id:"verify-delivery",disabled,onclick:move |_|send.call(Action::Checks),"{l.checks_only}"}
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
                if r.pending(){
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
                    if let Some(report)=&r.report{
                        for decision in &report.criteria {
                            p { strong {"#{decision.criterion} · " if decision.met {"{l.met}"} else {"{l.unmet}"} }
                                if let Some(text)=r.candidate().input.criteria.get(usize::from(decision.criterion.saturating_sub(1))) { " · {text}" }
                                code {"{decision.evidence}"}
                            }
                        }
                    }
                    for result in &r.candidate().checks {
                        div {class:"review-row",
                            strong {"#{result.check.criterion} · {result.owner} · {l.exit} {result.exit} · {result.duration_ms} ms"}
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
                        if let Some(criterion)=f.criterion {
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

#[test]
fn re_review_requires_a_new_completed_schedule() {
    assert_eq!(
        batch_finished(5, 5, Status::Finished, false),
        Err(Error::Stale)
    );
    assert_eq!(
        batch_finished(5, 6, Status::Failed, true),
        Err(Error::Uncertain)
    );
    for status in [Status::Active, Status::Waiting] {
        assert_eq!(batch_finished(5, 6, status, true), Ok(false));
        assert_eq!(batch_finished(5, 6, status, false), Err(Error::Uncertain));
    }
    assert_eq!(batch_finished(5, 7, Status::Finished, false), Ok(true));
}
