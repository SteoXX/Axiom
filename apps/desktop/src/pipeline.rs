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
    ids::RunId,
    planning::{Generation, TaskId},
    scheduler::{
        Control, Error, Launch, Observation, Provider, Requirements, Schedule, State, TaskState,
    },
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
    wake: bool,
    revision: usize,
    failure: bool,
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
    controlled: bool,
    pub operation: Option<axiom_engine::scheduler::OperationId>,
    pub worker: Option<Run>,
}

async fn open() -> Result<SqliteJournal, Error> {
    SqliteJournal::open(&profile_path().ok_or(Error::Storage)?)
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
                None => Provider::default(),
            };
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
                controlled: pool.controlled,
                worker,
            })
        }
    })
}

enum Command {
    Enqueue(Box<Generation>, String),
    Control(Schedule, Control),
    Inspect(RunId),
}

fn dispatch(mut driver: Signal<Driver>, discovery: Report, command: Command) {
    let cli = launcher(discovery).map(|local| local.worker());
    spawn_for_tool(driver, async move {
        let result = async {
            let db = open().await?;
            match command {
                Command::Enqueue(g, resources) => {
                    if execution::local_writer(&g).is_none()
                        || !cli.as_ref().ok_or(Error::Invalid)?.pool().await.controlled
                    {
                        return Err(Error::Invalid);
                    }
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
                    db.enqueue(&g, [(task.id.clone(), requirements)].into(), true)
                        .await?;
                }
                Command::Control(s, c) => db.control(&s, c).await?,
                Command::Inspect(run) => {
                    // Explicit recovery after a restart. Never steal the in-process
                    // driver's grant while its preflight is still in progress.
                    if !driver.peek().working {
                        for launch in db.active().await? {
                            if launch.generation.input.run == run {
                                db.recover_prelaunch(launch.lease.operation).await?;
                            }
                        }
                    }
                }
            }
            Ok::<_, Error>(db)
        }
        .await;
        {
            let mut d = driver.write();
            d.failure = result.is_err();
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
            if coordinate(&db, &cli, driver).await.is_err() {
                driver.write().failure = true;
            }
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
                worker::drive(&db, &launch, cli, step).await
            });
        };
        for launch in db.active().await? {
            queue(launch, false);
        }
        let pool = cli.pool().await;
        while let Some(launch) = db.reserve(&pool).await? {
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
                Ok(Ok(Observation::Running)) => running = true,
                Ok(Ok(Observation::Unknown)) => {}
                Ok(Ok(_)) => released = true,
                _ => driver.write().failure = true,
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
        if problem {p{role:"alert",class:"notice","{language.implementation_messages().stale_run}"}}
        if let Some(s)=snapshot.schedule {
            {{
                let active=s.tasks.iter().any(|t|matches!(t.state,TaskState::Active(_)));
                let pending=s.tasks.iter().any(|t|matches!(t.state,TaskState::Queued(_)));
                let paused=s.state==State::Paused;
                let cancel=s.clone();
                let action=s.clone();
                let retry=s.clone();
                let failed=s.tasks.iter().find(|t|t.state==TaskState::Failed && t.operation==snapshot.operation).map(|t|t.id.clone());
                let run=s.run;
                rsx!{
                    div{class:"plan-actions pipeline-bar",
                        strong {role:"status", {l.execution} " · " {s.tasks.iter().filter(|t|t.state==TaskState::Succeeded).count().to_string()} " / {s.tasks.len()}"}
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
                            button {id:"inspect-schedule",disabled:!online,onclick:move |_|send.call(Command::Inspect(run)), {l.inspect} }
                        }
                    }
                }
            }}
        }else if execution::local_writer(&g).is_none(){
            small{ {l.adapter} }
        }else if !snapshot.controlled{
            p{class:"notice", {l.profile} }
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
