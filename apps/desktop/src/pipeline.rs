//! Canvas owns the in-process driver. Navigation only drops its projection.
use crate::{
    canvas::{launcher, spawn_for_tool},
    discovery::Report,
    messages::Language,
    profile_path,
};
use axiom_engine::{
    execution,
    feature::Run,
    ids::{OperationId, RequestId, RunId},
    planning::{Generation, TaskId},
    scheduler::{Control, Error, Launch, Observation, Requirements, Schedule, State, TaskState},
};
use axiom_infrastructure::{
    SqliteJournal,
    worker::{self, Step},
    worktree_root,
};
use axiom_providers::WorkerCli;
use dioxus::prelude::*;
use std::time::Duration;
use tokio::task::JoinSet;

#[derive(Default)]
pub(crate) struct Driver {
    working: bool,
    // These are in-process preflights, never capacity counters. Admission
    // and all durable ownership remain in SQLite.
    starting: std::collections::BTreeSet<OperationId>,
    wake: bool,
    revision: usize,
    failure: Option<Error>,
}

impl Driver {
    fn recoverable(&self, task: TaskState) -> Option<OperationId> {
        match task {
            TaskState::Active(lease) if !self.starting.contains(&lease.operation) => {
                Some(lease.operation)
            }
            _ => None,
        }
    }
}

pub(crate) fn provide_driver(catalog: Signal<crate::catalog::State>, count: Signal<usize>) {
    let driver = use_signal(Driver::default);
    use_context_provider(|| driver);
    let active = use_memo(move || driver.read().working);
    let mut started = false;
    use_effect(move || {
        if active() {
            started = true;
        } else if started {
            started = false;
            crate::catalog::dispatch(catalog, count, None);
        }
    });
}

#[derive(Clone, PartialEq)]
pub(crate) struct Snapshot {
    pub schedule: Option<Schedule>,
    unavailable: Option<Error>,
    pub operation: Option<axiom_engine::scheduler::OperationId>,
    pub worker: Option<Run>,
}

async fn open() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) fn use_snapshot(
    run: RunId,
    selected: Option<TaskId>,
    discovery: Report,
) -> Resource<Result<Snapshot, Error>> {
    let driver = use_context::<Signal<Driver>>();
    let selected = use_reactive((&selected,), move |(selected,)| selected);
    let mut selected = selected;
    use_resource(move || {
        let _ = driver.read().revision;
        let cli = launcher(discovery);
        let id = selected();
        async move {
            let db = open().await?;
            let pool = match cli {
                Some(cli) => cli.worker().pool().await,
                None => Err(Error::Offline),
            };
            let unavailable = pool.as_ref().err().copied();
            let pool = pool.unwrap_or_default();
            let mut schedule = db.schedule(run, &pool).await?;
            if let Some(s) = &schedule {
                for task in &s.tasks {
                    if task.state == TaskState::Succeeded
                        && let Some(op) = task.operation
                        && !db
                            .revalidate_worker(run, op)
                            .await
                            .map_err(|_| Error::Storage)?
                    {
                        schedule = db.schedule(run, &pool).await?;
                        break;
                    }
                }
            }
            let operation = schedule
                .as_ref()
                .and_then(|s| s.tasks.iter().find(|t| Some(&t.id) == id.as_ref()))
                .and_then(|t| t.operation);
            let worker = match operation {
                Some(op) => db.worker_run(op).await.map_err(|_| Error::Storage)?,
                None => None,
            };
            Ok(Snapshot {
                schedule,
                operation,
                unavailable,
                worker,
            })
        }
    })
}

enum Command {
    Enqueue(Box<Generation>, String),
    Control(Schedule, Control),
    Inspect(Schedule),
}

fn dispatch(mut driver: Signal<Driver>, discovery: Report, command: Command) {
    let request = RequestId::new();
    let cli = launcher(discovery).map(|local| local.worker());
    spawn_for_tool(driver, async move {
        let result = async {
            let db = open().await?;
            match command {
                Command::Enqueue(g, resources) => {
                    cli.as_ref().ok_or(Error::Offline)?.pool().await?;
                    let (task, _) = execution::local_writer(&g).ok_or(Error::Invalid)?;
                    let requirements = Requirements {
                        resources: resources
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .collect(),
                        ..Default::default()
                    };
                    db.enqueue(request, &g, [(task.id.clone(), requirements)].into(), true)
                        .await?;
                }
                Command::Control(s, c) => db.control(request, &s, c).await?,
                Command::Inspect(snapshot) => {
                    // Fence only operations visible when the operator clicked.
                    // Another project may be waiting for this reservation.
                    let recover: Vec<_> = snapshot
                        .tasks
                        .iter()
                        .filter_map(|t| driver.peek().recoverable(t.state))
                        .collect();
                    db.reconcile_prelaunch(request, &snapshot, &recover).await?;
                }
            }
            Ok::<_, Error>(db)
        }
        .await;
        {
            let mut d = driver.write();
            d.failure = result.as_ref().err().copied();
            d.revision += 1;
        }
        let (Ok(db), Some(cli)) = (result, cli) else {
            return;
        };
        if driver.peek().working {
            driver.write().wake = true;
            return;
        }
        driver.write().working = true;
        loop {
            driver.write().wake = false;
            if let Err(error) = coordinate(&db, &cli, driver).await {
                driver.write().failure = Some(error);
            }
            driver.write().starting.clear();
            if !driver.peek().wake {
                break;
            }
        }
        driver.write().working = false;
    });
}

async fn coordinate(
    db: &SqliteJournal,
    cli: &WorkerCli,
    mut driver: Signal<Driver>,
) -> Result<(), Error> {
    let root = worktree_root(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)?;
    let mut delay = 3;
    loop {
        let mut jobs = JoinSet::new();
        let mut queue = |launch: Launch, fresh: bool| {
            let (db, cli, root) = (db.clone(), cli.clone(), root.clone());
            jobs.spawn(async move {
                let step = if fresh {
                    Step::Start(&root)
                } else {
                    Step::Inspect
                };
                (
                    launch.lease.operation,
                    worker::drive(&db, &launch, cli, step).await,
                )
            });
        };
        for launch in db.active().await? {
            queue(launch, false);
        }
        let pool = cli.pool().await.unwrap_or_default();
        while let Some(launch) = db.reserve(&pool).await? {
            driver.write().starting.insert(launch.lease.operation);
            queue(launch, true);
        }
        if jobs.is_empty() {
            if !db.waiting_for_capacity(&pool).await? {
                return Ok(());
            }
            // Other clients and earlier workflows also release shared slots.
            // Back off while waiting without a scheduled worker of our own.
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = (delay * 2).min(15);
            continue;
        }
        driver.write().revision += 1;
        let mut running = false;
        let mut released = false;
        while let Some(result) = jobs.join_next().await {
            match result {
                Ok((op, result)) => {
                    driver.write().starting.remove(&op);
                    match result {
                        Ok(Observation::Running) => running = true,
                        Ok(Observation::Unknown) => {}
                        Ok(_) => released = true,
                        Err(error) => {
                            driver.write().failure = Some(match error {
                                axiom_engine::feature::Error::Stale => Error::Stale,
                                axiom_engine::feature::Error::Storage => Error::Storage,
                                _ => Error::Worker,
                            })
                        }
                    }
                }
                Err(_) => driver.write().failure = Some(Error::Worker),
            }
            driver.write().revision += 1;
        }
        if !released {
            if !running && !db.waiting_for_capacity(&pool).await? {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = (delay + 1).min(10);
        } else {
            delay = 3;
        }
    }
}

pub(crate) use crate::messages::pipeline::label;

#[component]
pub(crate) fn Controls(
    g: Generation,
    snapshot: Snapshot,
    language: Language,
    discovery: Report,
    disabled: bool,
) -> Element {
    let l = language.pipeline();
    let mut resources = use_signal(String::new);
    let driver = use_context::<Signal<Driver>>();
    let mut consent = use_signal(|| false);
    let send = EventHandler::new(move |cmd| dispatch(driver, discovery, cmd));
    let online = crate::workspace::ready(discovery);
    let problem = driver.read().failure;
    rsx! {
        if let Some(error)=problem {p{role:"alert",class:"notice",{language.schedule_error(error)}}}
        if let Some(s)=snapshot.schedule {
            {{
                let active=s.tasks.iter().any(|t|matches!(t.state,TaskState::Active(_)));
                let pending=s.tasks.iter().any(|t|matches!(t.state,TaskState::Queued(_)));
                let paused=s.state==State::Paused;
                let cancel=s.clone();
                let action=s.clone();
                let retry=s.clone();
                let failed=s.tasks.iter().find(|t|t.state==TaskState::Failed && t.operation==snapshot.operation).map(|t|t.id.clone());
                let inspect=s.clone();
                rsx!{
                    div{class:"plan-actions pipeline-bar",
                        strong {role:"status", {l.execution} " · " {s.tasks.iter().filter(|t|t.state==TaskState::Succeeded).count().to_string()} " / {s.tasks.len()}"}
                        if (pending||active) && let Some(problem)=snapshot.unavailable {span {{language.schedule_error(problem)}}}
                        if s.state==State::Cancelled && active {
                            span{ {l.cancel_requested} }
                        } else if paused {span{ {l.paused} }}
                        if (active||pending) && s.state!=State::Cancelled {
                            button {id:"pause-schedule",onclick:move |_|send.call(Command::Control(action.clone(),if paused{Control::Resume}else{Control::Pause})),
                                if paused {{l.resume}}else{{l.pause}}
                            }
                            button {id:"cancel-schedule",onclick:move |_|send.call(Command::Control(cancel.clone(),Control::Cancel)), {l.cancel} }
                        }
                        if s.state!=State::Cancelled && let Some(id)=failed {
                            button {id:"retry-schedule",disabled:!online,onclick:move |_|send.call(Command::Control(retry.clone(),Control::Retry(id.clone()))), {l.retry} }
                        }
                        if active || pending {
                            button {id:"inspect-schedule",disabled:!online,onclick:move |_|send.call(Command::Inspect(inspect.clone())), {l.inspect} }
                        }
                    }
                }
            }}
        }else if execution::local_writer(&g).is_none(){
            small{ {l.adapter} }
        }else if let Some(problem)=snapshot.unavailable{
            p{class:"notice", {language.schedule_error(problem)} }
        }else{
            div{class:"plan-actions pipeline-bar",
                label{{l.resources} input{r#type:"text",id:"worker-resources",disabled,value:resources(),oninput:move|e|{consent.set(false);resources.set(e.value())}}}
                label{class:"plan-check",input{r#type:"checkbox",id:"worker-consent",checked:consent(),disabled,onchange:move|e|consent.set(e.checked())}
                    {l.consent} }
                button{id:"start-schedule",class:"primary",disabled:disabled||!online||!consent(),onclick:move|_|{
                    if *consent.peek(){consent.set(false);send.call(Command::Enqueue(Box::new(g.clone()),resources()));}
                },{l.run}}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::scheduler::Lease;

    #[test]
    fn recovery_guidance_distinguishes_qualification_and_observation_errors() {
        for language in [Language::English, Language::Italian] {
            let messages: std::collections::BTreeSet<_> = [
                Error::Storage,
                Error::Stale,
                Error::Worker,
                Error::Profile,
                Error::Offline,
                Error::Limit,
            ]
            .map(|error| language.schedule_error(error))
            .into();
            assert_eq!(messages.len(), 6);
        }
    }

    #[test]
    fn unrelated_waiters_and_starts_do_not_block_recovery_after_restart() {
        let mut driver = Driver {
            working: true,
            ..Default::default()
        };
        let stale = OperationId::new();
        let other = OperationId::new();
        driver.starting.insert(other);
        let active = |operation| {
            TaskState::Active(Lease {
                operation,
                slots: 1,
                cancel_requested: false,
                unknown: true,
                provider_capacity: 1,
            })
        };
        assert_eq!(driver.recoverable(active(other)), None);
        assert_eq!(driver.recoverable(active(stale)), Some(stale));
        assert_eq!(driver.recoverable(TaskState::Queued(None)), None);
    }
}
