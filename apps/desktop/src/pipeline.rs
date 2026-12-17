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
        Blocked, Control, Error, Launch, Observation, Provider, Schedule, State, TaskState,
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
            let schedule = db.schedule(run, &pool).await?;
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
    Enqueue(Box<Generation>),
    Control(Schedule, Control),
    Inspect,
}

fn dispatch(mut driver: Signal<Driver>, discovery: Report, command: Command) {
    let cli = launcher(discovery).map(|local| local.worker());
    spawn_for_tool(driver, async move {
        let result = async {
            let db = open().await?;
            match command {
                Command::Enqueue(g) => {
                    if execution::local_writer(&g).is_none()
                        || !cli.as_ref().ok_or(Error::Invalid)?.pool().await.controlled
                    {
                        return Err(Error::Invalid);
                    }
                    db.enqueue(&g, Default::default(), true).await?;
                }
                Command::Control(s, c) => db.control(&s, c).await?,
                Command::Inspect => {}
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
            return Ok(());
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
            if !running {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = (delay + 1).min(10);
        } else {
            delay = 3;
        }
    }
}

pub(crate) fn label(l: Language, state: TaskState) -> &'static str {
    let tr = |en, it| l.translated(en, it);
    match state {
        TaskState::Queued(None) => tr("Ready", "Pronta"),
        TaskState::Queued(Some(b)) => match b {
            Blocked::Paused => tr("Paused", "In pausa"),
            Blocked::Dependency => tr("Waiting for dependencies", "In attesa di dipendenze"),
            Blocked::Permission => tr("Permission required", "Servono permessi"),
            Blocked::PaidUsage => tr("Billing blocked", "Spesa bloccata"),
            Blocked::Capability => tr("Missing capability", "Funzione mancante"),
            Blocked::Opaque => tr("Delegation unbounded", "Deleghe senza limite"),
            Blocked::Depth => tr("Depth limit", "Limite di profondità"),
            Blocked::Attempts => tr("Attempt limit", "Limite di tentativi"),
            Blocked::Files => tr("Files in use", "File occupati"),
            Blocked::Resource => tr("Resource in use", "Risorsa occupata"),
            Blocked::Project => tr("Project limit", "Limite del progetto"),
            Blocked::Global => tr("Global limit", "Limite globale"),
            Blocked::Provider => tr("Provider limit", "Limite del provider"),
        },
        TaskState::Active(a) if a.unknown => tr("Outcome unknown", "Esito incerto"),
        TaskState::Active(a) if a.cancel_requested => tr("Stop requested", "Arresto richiesto"),
        TaskState::Active(_) => tr("Running", "In esecuzione"),
        TaskState::Succeeded => tr("Verified", "Verificata"),
        TaskState::Failed => tr("Failed", "Non riuscita"),
        TaskState::Cancelled => tr("Cancelled", "Annullata"),
    }
}

#[component]
pub(crate) fn Controls(
    g: Generation,
    snapshot: Snapshot,
    language: Language,
    discovery: Report,
    disabled: bool,
) -> Element {
    let tr = |en, it| language.translated(en, it);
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
                rsx!{
                    div{class:"plan-actions pipeline-bar",
                        strong {role:"status", {tr("Execution","Esecuzione")} " · " {s.tasks.iter().filter(|t|t.state==TaskState::Succeeded).count().to_string()} " / {s.tasks.len()}"}
                        if s.state==State::Cancelled && active {
                            span{ {tr("Cancellation requested. T3 may still be working.","Annullamento richiesto. T3 potrebbe essere ancora attivo.")} }
                        } else if paused {span{ {tr("New starts paused","Nuovi avvii sospesi")} }}
                        if (active||pending) && s.state!=State::Cancelled {
                            button {id:"pause-schedule",onclick:move |_|send.call(Command::Control(action.clone(),if paused{Control::Resume}else{Control::Pause})),
                                if paused {{tr("Resume scheduling","Riprendi pianificazione")}}else{{tr("Pause new starts","Sospendi nuovi avvii")}}
                            }
                            button {id:"cancel-schedule",onclick:move |_|send.call(Command::Control(cancel.clone(),Control::Cancel)), {tr("Request cancellation","Richiedi annullamento")} }
                        }
                        if active || pending {
                            button {id:"inspect-schedule",disabled:!online,onclick:move |_|send.call(Command::Inspect), {tr("Reconcile and continue","Riconcilia e continua")} }
                        }
                    }
                }
            }}
        }else if execution::local_writer(&g).is_none(){
            small{ {tr("This plan requires an integration adapter.","Il piano richiede un adattatore di integrazione.")} }
        }else if !snapshot.controlled{
            p{class:"notice", {tr("Start the dedicated T3 worker profile with delegation disabled.","Avvia il profilo T3 dedicato con delega disabilitata.")} }
        }else{
            div{class:"plan-actions pipeline-bar",
                label{class:"plan-check",input{r#type:"checkbox",id:"worker-consent",checked:consent(),disabled,onchange:move|e|consent.set(e.checked())}
                    {tr("Authorize local Codex Sol Medium and the listed checks. Worktrees do not sandbox commands.","Autorizzo Codex Sol Medium locale e le verifiche indicate. I worktree non isolano i comandi.")} }
                button{id:"start-schedule",class:"primary",disabled:disabled||!online||!consent(),onclick:move|_|{
                    if *consent.peek(){consent.set(false);send.call(Command::Enqueue(Box::new(g.clone())));}
                },{tr("Run plan","Esegui piano")}}
            }
        }
    }
}
