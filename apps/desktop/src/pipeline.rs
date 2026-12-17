//! Canvas owns the in-process driver. Navigation only drops its projection.
mod publication;
mod review;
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
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::Notify,
    task::{Id, JoinSet},
};

#[derive(Default)]
pub(crate) struct Driver {
    working: bool,
    reviewing: BTreeSet<RunId>,
    review_failures: BTreeMap<RunId, WorkerError>,
    // These are in-process preflights, never capacity counters. Admission
    // and all durable ownership remain in SQLite.
    starting: BTreeSet<OperationId>,
    wake: Option<RunId>,
    admissions: Arc<Notify>,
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
            TaskState::Active(lease)
                if !lease.invalid_scope && !self.starting.contains(&lease.operation) =>
            {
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
    publication::provide();
    let driver = use_signal(Driver::default);
    use_context_provider(|| driver);
    let active = use_memo(move || driver.read().working || !driver.read().reviewing.is_empty());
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
    review: Option<review::View>,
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
) -> Resource<Result<Snapshot, Error>> {
    let mut driver = use_context::<Signal<Driver>>();
    let mut selection = use_reactive((&run, &selected), |selection| selection);
    use_resource(move || {
        let _ = driver.read().revision;
        let cli = launcher(discovery);
        let (run, id) = selection();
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
            let review = match schedule.as_ref() {
                Some(_) => Some(review::View::load(&db, run).await.map_err(worker_error)?),
                None => None,
            };
            Ok(Snapshot {
                review,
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
        wake_workers(db, cli, driver, run);
    });
}

fn wake_workers(db: SqliteJournal, cli: WorkerCli, mut driver: Signal<Driver>, run: RunId) {
    if driver.peek().working {
        driver.write().wake = Some(run);
        driver.peek().admissions.notify_one();
        return;
    }
    driver.write().working = true;
    spawn_for_tool(driver, async move {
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

type Outcome = Result<Observation, Error>;

#[derive(Default)]
struct Batch {
    jobs: JoinSet<Outcome>,
    owners: BTreeMap<Id, (RunId, OperationId)>,
}

impl Batch {
    // A long independent check can still be running when another project
    // becomes ready. Dropping the wait for a join leaves all jobs owned.
    async fn next(&mut self, admissions: &Notify) -> Option<(Id, Outcome)> {
        tokio::select! {
            _ = admissions.notified() => None,
            joined = self.jobs.join_next_with_id() => joined.map(|result| {
                result.unwrap_or_else(|error| (error.id(), Err(Error::Worker)))
            }),
        }
    }
}

async fn coordinate(
    db: &SqliteJournal,
    cli: &WorkerCli,
    mut driver: Signal<Driver>,
) -> Result<(), Error> {
    let root = worktree_root(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)?;
    let admissions = driver.peek().admissions.clone();
    let queue = |batch: &mut Batch, launch: Launch, fresh: bool| {
        let (db, cli, root) = (db.clone(), cli.clone(), root.clone());
        let owner = (launch.generation.input.run, launch.lease.operation);
        let handle = batch.jobs.spawn(async move {
            let step = if fresh {
                Step::Start(&root)
            } else {
                Step::Inspect
            };
            worker::drive(&db, &launch, cli, step)
                .await
                .map_err(worker_error)
        });
        batch.owners.insert(handle.id(), owner);
    };
    let admit = async |batch: &mut Batch, mut state: Signal<Driver>| {
        let pool = cli.pool().await.unwrap_or_default();
        while let Some(launch) = db.reserve(&pool).await? {
            state.write().starting.insert(launch.lease.operation);
            queue(batch, launch, true);
            state.write().revision += 1;
        }
        Ok::<_, Error>(pool)
    };
    let mut delay = 3;
    loop {
        let mut batch = Batch::default();
        for launch in db.active().await? {
            if launch.scopes_valid() {
                queue(&mut batch, launch, false);
            }
        }
        let mut pool = admit(&mut batch, driver).await;
        if batch.jobs.is_empty() {
            if !db.waiting_for_capacity(&pool?).await? {
                return Ok(());
            }
            tokio::select! {
                _ = admissions.notified() => delay = 3,
                _ = tokio::time::sleep(Duration::from_secs(delay)) => delay = (delay * 2).min(15),
            }
            continue;
        }
        driver.write().revision += 1;
        let mut running = false;
        let mut released = false;
        while !batch.jobs.is_empty() {
            let Some((id, result)) = batch.next(&admissions).await else {
                // A notification permits another admission scan only. Never
                // inspect the batch again or drop its jobs on a storage error.
                if pool.is_ok() {
                    pool = admit(&mut batch, driver).await;
                }
                continue;
            };
            let (run, op) = batch.owners.remove(&id).ok_or(Error::Worker)?;
            driver.write().worker_result(run, op, result);
            match result {
                Ok(Observation::Running) => running = true,
                Ok(Observation::Unknown) | Err(_) => {}
                Ok(_) => {
                    released = true;
                    if !batch.jobs.is_empty() && pool.is_ok() {
                        pool = admit(&mut batch, driver).await;
                    }
                }
            }
        }
        let pool = pool?;
        if !released {
            if !running && !db.waiting_for_capacity(&pool).await? {
                return Ok(());
            }
            tokio::select! {
                _ = admissions.notified() => delay = 3,
                _ = tokio::time::sleep(Duration::from_secs(delay)) => delay = (delay + 1).min(10),
            }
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
                let checks=if s.state!=State::Cancelled && snapshot.review.as_ref().is_some_and(|v|v.current.is_none()){
                    s.tasks.iter().filter(|t|t.state==TaskState::Failed && s.standalone_check(&t.id))
                        .map(|t|(t.id.clone(),s.derived[&t.id].clone())).collect::<Vec<_>>()
                }else{vec![]};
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
                        if s.state!=State::Cancelled && s.derived.is_empty() && snapshot.review.as_ref().is_some_and(|v| v.current.is_none()) && let Some(id)=failed {
                            button {id:"retry-schedule",disabled:!online,onclick:move |_|send.call(Command::Control(retry.clone(),Control::Retry(id.clone()))), {l.retry} }
                        }
                        for (id,owner) in checks {
                            {{
                                let retry_check=s.clone();
                                rsx!{
                                    button {key:"{id}",disabled:disabled||!online,onclick:move |_|send.call(Command::Control(retry_check.clone(),Control::Retry(id.clone()))), "{l.retry} · {owner}" }
                                }
                            }}
                        }
                        if active || pending {
                            button {id:"inspect-schedule",disabled:!online,onclick:move |_|send.call(Command::Inspect(inspect.clone())), {l.inspect} }
                        }
                    }
                    if has_writer && let Some(view) = snapshot.review {
                        {{
                            let run=s.run;
                            let sequence=s.sequence;
                            let finished=s.status()==axiom_engine::history::Status::Finished;
                            let revision=view.current.as_ref().map_or(0,|r|r.revision);
                            let reviewing=driver.read().reviewing.contains(&run);
                            rsx!{
                                review::Panel { schedule:s, view, language, discovery, disabled:disabled || !online }
                                for key in [(run,sequence,revision)] {
                                    publication::Panel {
                                        key:"{key:?}", run, sequence, finished, language,
                                        registrations:g.workspace.as_ref().map(|w|w.registrations.clone()).unwrap_or_default(),
                                        disabled:disabled || reviewing
                                    }
                                }
                            }
                        }}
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

    #[tokio::test]
    async fn another_project_can_wake_the_batch_before_a_long_check_finishes() {
        let mut batch = Batch::default();
        let admissions = Notify::new();
        let (finish, pending) = tokio::sync::oneshot::channel();
        let catalog = batch.jobs.spawn(async { pending.await.unwrap() }).id();
        admissions.notify_one();
        assert_eq!(batch.next(&admissions).await, None);
        let sibling = batch.jobs.spawn(async { Ok(Observation::Failed) }).id();
        assert_eq!(
            batch.next(&admissions).await,
            Some((sibling, Ok(Observation::Failed)))
        );
        finish.send(Ok(Observation::Succeeded)).unwrap();
        assert_eq!(
            batch.next(&admissions).await,
            Some((catalog, Ok(Observation::Succeeded)))
        );
        assert!(batch.jobs.is_empty());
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
                invalid_scope: false,
            })
        };
        assert_eq!(driver.recoverable(active(other)), None);
        assert_eq!(driver.recoverable(active(stale)), Some(stale));
        assert_eq!(driver.recoverable(TaskState::Queued(None)), None);
    }
}
