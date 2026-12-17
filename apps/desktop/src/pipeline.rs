//! Canvas owns the in-process driver. Navigation only drops its projection.
use crate::{
    canvas::{launcher, spawn_for_tool},
    discovery::Report,
    messages::Language,
    profile_path,
};
use axiom_engine::{
    clarification::Error as ProviderError,
    execution,
    feature::{Error as WorkerError, Run},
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
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};
use tokio::task::JoinSet;

#[derive(Default)]
pub(crate) struct Driver {
    working: bool,
    // These are in-process preflights, never capacity counters. Admission
    // and all durable ownership remain in SQLite.
    starting: BTreeSet<OperationId>,
    wake: Option<RunId>,
    revision: usize,
    command_failures: BTreeMap<RunId, Error>,
    worker_failures: BTreeMap<(RunId, OperationId), Error>,
}

impl Driver {
    fn report(&mut self, run: RunId, problem: Option<Error>) {
        if let Some(error) = problem {
            self.command_failures.insert(run, error);
        } else {
            self.command_failures.remove(&run);
        }
        self.revision += 1;
    }

    fn worker_result(
        &mut self,
        run: RunId,
        operation: OperationId,
        result: Result<Observation, Error>,
    ) {
        self.starting.remove(&operation);
        match result {
            Err(error) => {
                self.worker_failures.insert((run, operation), error);
            }
            Ok(Observation::Unknown) => {}
            Ok(_) => self.retire(run, operation),
        }
        self.revision += 1;
    }

    fn retire(&mut self, run: RunId, operation: OperationId) {
        self.worker_failures.remove(&(run, operation));
    }

    fn recoverable(&self, task: TaskState) -> Option<OperationId> {
        match task {
            TaskState::Active(lease) if !self.starting.contains(&lease.operation) => {
                Some(lease.operation)
            }
            _ => None,
        }
    }
}

fn worker_error(error: WorkerError) -> Error {
    use ProviderError as P;
    use WorkerError as W;
    match error {
        W::Storage | W::Provider(P::Storage | P::NewerSchema) => Error::Storage,
        W::Stale | W::Provider(P::Stale) => Error::Stale,
        W::Provider(P::Unavailable | P::Timeout) => Error::Offline,
        W::Provider(P::ProjectAmbiguous | P::Denied | P::ModelUnavailable) => Error::Profile,
        W::Provider(P::Limit) => Error::Limit,
        _ => Error::Worker,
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
    pub integration: Option<axiom_infrastructure::integration::Record>,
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
    unsupported: bool,
) -> Resource<Result<Snapshot, Error>> {
    let mut driver = use_context::<Signal<Driver>>();
    let mut selection = use_reactive((&run, &selected, &unsupported), |selection| selection);
    use_resource(move || {
        let _ = driver.read().revision;
        let (run, id, unsupported) = selection();
        let cli = if unsupported {
            None
        } else {
            launcher(discovery)
        };
        async move {
            let db = open().await?;
            let pool = match cli {
                Some(cli) => cli.worker().pool().await,
                None => Err(Error::Offline),
            };
            let unavailable = pool.as_ref().err().copied();
            let pool = pool.unwrap_or_default();
            let mut schedule = db.schedule(run, &pool).await?;
            if !unsupported && let Some(s) = &schedule {
                for task in &s.tasks {
                    if task.state != TaskState::Succeeded {
                        continue;
                    }
                    let op = task.operation.ok_or(Error::Stale)?;
                    let result = match db.revalidate_worker(run, op).await {
                        Ok(true) => Ok(Observation::Succeeded),
                        Ok(false) => Err(Error::Worker),
                        Err(error) => Err(worker_error(error)),
                    };
                    // A change wakes this resource again. Keep the diagnostic
                    // through the refresh without triggering a read/write loop.
                    if driver.peek().worker_failures.get(&(run, op)).copied() != result.err() {
                        driver.write().worker_result(run, op, result);
                    }
                    if let Err(problem) = result {
                        schedule = db.schedule(run, &pool).await?;
                        if schedule.as_ref().is_some_and(|s| {
                            s.tasks
                                .iter()
                                .any(|t| t.operation == Some(op) && t.state == TaskState::Succeeded)
                        }) {
                            return Err(problem);
                        }
                        break;
                    }
                }
            }
            let operation = schedule
                .as_ref()
                .and_then(|s| s.tasks.iter().find(|t| Some(&t.id) == id.as_ref()))
                .and_then(|t| t.operation);
            let worker = match operation {
                Some(op) => db.worker_run(op).await.map_err(worker_error)?,
                None => None,
            };
            let integration = match operation {
                Some(op) => db.integration(op).await.map_err(worker_error)?,
                None => None,
            };
            Ok(Snapshot {
                integration,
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

/// Bare resource names serialize all tasks using the name. An explicit
/// task selector lets the operator allocate different ports to siblings.
fn resources_for(g: &Generation, text: &str) -> Result<BTreeMap<TaskId, Requirements>, Error> {
    if !execution::supported(g) {
        return Err(Error::Invalid);
    }
    let mut tasks: BTreeMap<_, _> = g
        .plan()
        .ok_or(Error::Invalid)?
        .tasks
        .iter()
        .map(|task| (task.id.clone(), Requirements::default()))
        .collect();
    for token in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((id, name)) = token.split_once('=') {
            let id = TaskId::try_from(id.trim().to_owned()).map_err(|_| Error::Invalid)?;
            tasks
                .get_mut(&id)
                .ok_or(Error::Invalid)?
                .resources
                .insert(name.trim().to_owned());
        } else {
            for requirement in tasks.values_mut() {
                requirement.resources.insert(token.to_owned());
            }
        }
    }
    Ok(tasks)
}

fn dispatch(mut driver: Signal<Driver>, discovery: Report, command: Command) {
    let run = match &command {
        Command::Enqueue(g, _) => g.input.run,
        Command::Control(s, _) | Command::Inspect(s) => s.run,
    };
    let request = RequestId::new();
    let cli = launcher(discovery).map(|local| local.worker());
    spawn_for_tool(driver, async move {
        let result = async {
            let db = open().await?;
            match command {
                Command::Enqueue(g, resources) => {
                    cli.as_ref().ok_or(Error::Offline)?.pool().await?;
                    let requirements = resources_for(&g, &resources)?;
                    db.enqueue_local(request, &g, requirements, true).await?;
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
                    for op in db.reconcile_prelaunch(request, &snapshot, &recover).await? {
                        driver.write().retire(run, op);
                    }
                }
            }
            Ok::<_, Error>(db)
        }
        .await;
        driver.write().report(run, result.as_ref().err().copied());
        let (Ok(db), Some(cli)) = (result, cli) else {
            return;
        };
        if driver.peek().working {
            driver.write().wake = Some(run);
            return;
        }
        driver.write().working = true;
        let mut owner = run;
        loop {
            if let Err(error) = coordinate(&db, &cli, driver).await {
                driver.write().report(owner, Some(error));
            }
            driver.write().starting.clear();
            let Some(next) = driver.write().wake.take() else {
                break;
            };
            owner = next;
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
        // One scan can serve several projects. Keep ownership outside each
        // spawned job so even a failed join reports to the original run.
        let mut owners = BTreeMap::new();
        let mut queue = |launch: Launch, fresh: bool| {
            let (db, cli, root) = (db.clone(), cli.clone(), root.clone());
            let owner = (launch.generation.input.run, launch.lease.operation);
            let handle = jobs.spawn(async move {
                let step = if fresh {
                    Step::Start(&root)
                } else {
                    Step::Inspect
                };
                worker::drive(&db, &launch, cli, step)
                    .await
                    .map_err(worker_error)
            });
            owners.insert(handle.id(), owner);
        };
        for launch in db.active().await? {
            if launch.generation.has_local_bindings() {
                queue(launch, false);
            }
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
        while let Some(joined) = jobs.join_next_with_id().await {
            let (id, result) = match joined {
                Ok(pair) => pair,
                Err(error) => (error.id(), Err(Error::Worker)),
            };
            let (run, op) = owners.remove(&id).ok_or(Error::Worker)?;
            driver.write().worker_result(run, op, result);
            match result {
                Ok(Observation::Running) => running = true,
                Ok(Observation::Unknown) | Err(_) => {}
                Ok(_) => released = true,
            }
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
    let has_writer = g
        .plan()
        .is_some_and(|p| p.tasks.iter().any(|t| execution::writer(t).is_some()));
    let mut resources = use_signal(String::new);
    let driver = use_context::<Signal<Driver>>();
    let mut consent = use_signal(|| false);
    let send = EventHandler::new(move |cmd| dispatch(driver, discovery, cmd));
    let online = crate::workspace::ready(discovery);
    let problem = driver.read().command_failures.get(&g.input.run).copied();
    let worker_problem = snapshot.operation.and_then(|op| {
        driver
            .read()
            .worker_failures
            .get(&(g.input.run, op))
            .copied()
    });
    rsx! {
        if let Some(error)=problem {p{role:"alert",class:"notice",{language.schedule_error(error)}}}
        if worker_problem != problem && let Some(error)=worker_problem {
            p{role:"alert",class:"notice",{language.schedule_error(error)}}
        }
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
        }else if !execution::supported(&g){
            small{ {l.adapter} }
        }else if let Some(problem)=snapshot.unavailable{
            p{class:"notice", {language.schedule_error(problem)} }
        }else{
            div{class:"plan-actions pipeline-bar",
                label{{l.resources} input{r#type:"text",id:"worker-resources",placeholder:"B=port:8101, C=port:8102",disabled,value:resources(),oninput:move|e|{consent.set(false);resources.set(e.value())}}}
                label{class:"plan-check",input{r#type:"checkbox",id:"worker-consent",checked:consent(),disabled,onchange:move|e|consent.set(e.checked())}
                    if has_writer {{l.consent}} else {{l.checks_consent}} }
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
    fn unsupported_routes_explain_the_safe_next_step_in_both_languages() {
        use axiom_engine::planning::review::LocalBindingError::{LinkedTarget, Mismatch};
        for (language, verify, projects, reserved) in [
            (
                Language::English,
                "Check the original environment",
                "Projects",
                "Capacity reserved",
            ),
            (
                Language::Italian,
                "Verifica l’ambiente",
                "Progetti",
                "Capacità riservata",
            ),
        ] {
            let linked = language.route_error(LinkedTarget);
            let mismatch = language.route_error(Mismatch);
            assert!(linked.contains(verify) && linked.contains("T3 Code"));
            assert!(mismatch.contains(projects));
            assert_ne!(linked, mismatch);
            assert_eq!(language.pipeline().reserved, reserved);
            let labels = language.pipeline();
            assert!(labels.environment_id.contains("T3"));
            assert_ne!(labels.environment_id, labels.operation_id);
            assert_ne!(
                labels.operation_id,
                language.other().pipeline().operation_id
            );
            assert_ne!(
                labels.environment_id,
                language.other().pipeline().environment_id
            );
        }
    }

    #[test]
    fn checks_only_consent_never_requests_a_model() {
        for language in [Language::English, Language::Italian] {
            let labels = language.pipeline();
            assert!(labels.consent.contains("Codex"));
            assert!(!labels.checks_consent.is_empty());
            assert!(!labels.checks_consent.contains("Codex"));
            assert!(!labels.checks_consent.contains("Sol Medium"));
        }
    }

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
    fn worker_diagnostics_select_the_matching_recovery_guidance_in_both_languages() {
        use ProviderError as P;
        use WorkerError as W;
        for (cause, expected) in [
            (W::Storage, Error::Storage),
            (W::Stale, Error::Stale),
            (W::Provider(P::Stale), Error::Stale),
            (W::Provider(P::Unavailable), Error::Offline),
            (W::Provider(P::Timeout), Error::Offline),
            (W::Provider(P::ProjectAmbiguous), Error::Profile),
            (W::Provider(P::Denied), Error::Profile),
            (W::Provider(P::Limit), Error::Limit),
            (W::Provider(P::NativeRequest), Error::Worker),
            (W::Uncertain, Error::Worker),
            (W::Git, Error::Worker),
        ] {
            let category = worker_error(cause);
            assert_eq!(category, expected);
            let en = Language::English.schedule_error(category);
            let it = Language::Italian.schedule_error(category);
            assert!(!en.is_empty() && !it.is_empty() && en != it);
        }
    }

    #[test]
    fn commands_and_worker_results_do_not_overwrite_another_runs_problem() {
        let mut driver = Driver::default();
        let a = RunId::new();
        let b = RunId::new();
        let op_a = OperationId::new();
        let op_b = OperationId::new();
        driver.starting.extend([op_a, op_b]);
        driver.report(a, Some(Error::Stale));
        driver.report(b, None);
        assert_eq!(driver.command_failures.get(&a), Some(&Error::Stale));
        assert!(!driver.command_failures.contains_key(&b));
        driver.worker_result(b, op_b, Err(Error::Offline));
        assert_eq!(driver.command_failures.get(&a), Some(&Error::Stale));
        assert_eq!(
            driver.worker_failures.get(&(b, op_b)),
            Some(&Error::Offline)
        );
        assert_eq!(driver.starting, BTreeSet::from([op_a]));
        driver.worker_result(a, op_a, Ok(Observation::Running));
        driver.report(a, None);
        assert!(!driver.command_failures.contains_key(&a));
        assert_eq!(
            driver.worker_failures.get(&(b, op_b)),
            Some(&Error::Offline)
        );
        driver.worker_result(b, op_b, Ok(Observation::Succeeded));
        assert!(driver.command_failures.is_empty());
        assert!(driver.worker_failures.is_empty());
    }

    #[test]
    fn successful_controls_and_unknown_observations_preserve_operation_diagnostics() {
        let mut driver = Driver::default();
        let run = RunId::new();
        let op = OperationId::new();
        let other = OperationId::new();
        driver.worker_result(run, op, Err(Error::Offline));
        driver.worker_result(run, other, Err(Error::Profile));
        // Pause, resume and cancel all use this command acknowledgement.
        driver.report(run, None);
        assert_eq!(
            driver.worker_failures.get(&(run, op)),
            Some(&Error::Offline)
        );
        driver.report(run, Some(Error::Storage));
        driver.worker_result(run, op, Ok(Observation::Unknown));
        driver.worker_result(run, other, Ok(Observation::Running));
        assert_eq!(driver.command_failures.get(&run), Some(&Error::Storage));
        assert_eq!(
            driver.worker_failures.get(&(run, op)),
            Some(&Error::Offline)
        );
        assert!(!driver.worker_failures.contains_key(&(run, other)));
        driver.worker_result(run, other, Err(Error::Worker));
        driver.retire(run, other);
        assert_eq!(
            driver.worker_failures.get(&(run, op)),
            Some(&Error::Offline)
        );
        driver.worker_result(run, op, Ok(Observation::Cancelled));
        assert!(driver.worker_failures.is_empty());
        assert_eq!(driver.command_failures.get(&run), Some(&Error::Storage));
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
