//! Canvas projects journal snapshots and submits versioned scheduling commands.
pub(crate) mod coverage;
mod publication;
pub(crate) mod review;
pub(crate) mod verification;
use crate::{
    canvas::{eligible, spawn_for_tool},
    discovery::Report,
    messages::Language,
    profile_path,
};
use axiom_background::{ScheduleCommand, worker_error};
use axiom_engine::{
    execution,
    feature::{Error as WorkerError, Run},
    ids::{OperationId, RunId},
    planning::{Generation, TaskId},
    scheduler::{
        Blocked, Control, Error, Observation, Provider, Requirements, Schedule, State, TaskState,
    },
};
use axiom_infrastructure::SqliteJournal;
use dioxus::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(crate) struct Driver {
    working: bool,
    reviewing: BTreeSet<RunId>,
    review_failures: BTreeMap<RunId, WorkerError>,
    recoveries: BTreeMap<OperationId, verification::Submission>,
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
}

pub(crate) fn provide_driver(catalog: Signal<crate::catalog::State>, count: Signal<usize>) {
    publication::provide();
    let mut driver = use_signal(Driver::default);
    let status = crate::lifecycle::status();
    use_effect(move || {
        let working = status.read().as_ref().is_some_and(|s| s.working);
        if driver.peek().working != working {
            driver.write().working = working;
        }
    });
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
    pub automated: bool,
    exhausted_retries: BTreeSet<TaskId>,
    pub(crate) review: Option<review::View>,
    pub(crate) verification: Option<axiom_infrastructure::verification::Recovery>,
    pub(crate) eligibility: Eligibility,
    pub operation: Option<axiom_engine::scheduler::OperationId>,
    pub worker: Option<Run>,
    pub integration: Option<axiom_infrastructure::integration::Record>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Eligibility {
    #[default]
    Checking,
    Unavailable(Error),
    Ready,
}

impl Eligibility {
    pub(crate) fn project(
        discovery: UseResourceState,
        workers: UseResourceState,
        pool: Option<Result<Provider, Error>>,
    ) -> (Self, Provider) {
        if discovery != UseResourceState::Ready || workers != UseResourceState::Ready {
            return (Self::Checking, Provider::default());
        }
        match pool {
            Some(Ok(provider)) => (Self::Ready, provider),
            Some(Err(error)) => (Self::Unavailable(error), Provider::default()),
            None => (Self::Checking, Provider::default()),
        }
    }

    fn checking(language: Language) -> &'static str {
        language.translated(
            "Checking T3 worker availability…",
            "Verifica della disponibilità dei worker T3…",
        )
    }

    fn message(self, language: Language) -> Option<&'static str> {
        match self {
            Self::Checking => Some(Self::checking(language)),
            Self::Unavailable(error) => Some(language.schedule_error(error)),
            Self::Ready => None,
        }
    }

    // Only the provider diagnosis is provisional. Keep durable blockers,
    // completed tasks and reconciliation controls visible during discovery.
    pub(crate) fn label(self, language: Language, state: TaskState) -> &'static str {
        if self == Self::Checking && matches!(state, TaskState::Queued(Some(Blocked::Unavailable)))
        {
            Self::checking(language)
        } else {
            crate::messages::pipeline::label(language, state)
        }
    }
}

async fn open() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) fn use_pool(discovery: Report) -> Resource<Result<Provider, Error>> {
    // T3 eligibility changes on discovery. Telemetry updates must not
    // repeatedly invoke the provider CLI while a check is running.
    use_resource(move || {
        let available = eligible(discovery);
        async move {
            use axiom_background::workflows::{Command, Reply};
            if !available {
                return Err(Error::Offline);
            }
            match crate::lifecycle::submit(Command::Eligibility).await {
                Ok(Reply::Eligibility(result)) => result,
                _ => Err(Error::Offline),
            }
        }
    })
}

pub(crate) fn use_snapshot(
    run: RunId,
    selected: Option<TaskId>,
    discovery: Report,
) -> Resource<Result<Snapshot, Error>> {
    let mut driver = use_context::<Signal<Driver>>();
    let mut selection = use_reactive((&run, &selected), |selection| selection);
    let pool = use_pool(discovery);
    let mut verified = use_signal(|| None);
    let status = crate::lifecycle::status();
    use_resource(move || {
        let _ = crate::lifecycle::epoch();
        let instance = status.peek().as_ref().map(|s| s.instance);
        let revision = driver.read().revision;
        let (run, id) = selection();
        // A pending engine response carries neither an offline diagnosis
        // nor permission to offer a launch from a previous pool.
        let (eligibility, pool) = Eligibility::project(
            *discovery.state().read(),
            *pool.state().read(),
            pool.read().clone(),
        );
        async move {
            let db = open().await?;
            let mut schedule = db.schedule(run, &pool).await?;
            if let Some(s) = &schedule
                && let Some(instance) = instance
                && *verified.peek() != Some((instance, run, s.sequence, revision))
            {
                let key = (instance, run, s.sequence, revision);
                for task in &s.tasks {
                    if task.state != TaskState::Succeeded {
                        continue;
                    }
                    let op = task.operation.ok_or(Error::Stale)?;
                    let result = submit(ScheduleCommand::Revalidate(run, op))
                        .await
                        .map(|_| Observation::Succeeded);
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
                verified.set(Some(key));
            }
            let operation = match (&schedule, &id) {
                (Some(schedule), Some(id)) => db
                    .displayed_operation(schedule, id)
                    .await
                    .map_err(|_| Error::Storage)?,
                _ => None,
            };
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
            let verification = if schedule.is_some() {
                db.verification(run).await.map_err(worker_error)?
            } else {
                None
            };
            let exhausted_retries = match &schedule {
                Some(s) => db.exhausted_retries(s).await.map_err(|_| Error::Storage)?,
                None => BTreeSet::new(),
            };
            let automated = db
                .automation(run)
                .await
                .map_err(worker_error)?
                .is_some_and(|stage| stage.active());
            Ok(Snapshot {
                exhausted_retries,
                automated,
                review,
                verification,
                integration,
                schedule,
                operation,
                eligibility,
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

async fn submit(command: ScheduleCommand) -> Result<(), Error> {
    use axiom_background::Error as Ipc;
    let result = match crate::lifecycle::client().await {
        Ok(client) => client.schedule(command).await,
        Err(error) => Err(error),
    };
    result.map_err(|error| match error {
        Ipc::Schedule(problem) => problem,
        Ipc::Storage => Error::Storage,
        Ipc::Stale => Error::Stale,
        Ipc::Paused => Error::Paused,
        Ipc::Reconciling => Error::Stale,
        Ipc::Uncertain | Ipc::Protocol => Error::Unconfirmed,
        _ => Error::Offline,
    })
}

fn dispatch(mut driver: Signal<Driver>, command: Command) {
    let run = match &command {
        Command::Enqueue(g, _) => g.input.run,
        Command::Control(s, _) | Command::Inspect(s) => s.run,
    };
    spawn_for_tool(driver, async move {
        let result = async {
            let command = match command {
                Command::Enqueue(g, text) => {
                    let resources = resources_for(&g, &text)?;
                    ScheduleCommand::Enqueue(g, resources)
                }
                Command::Control(s, c) => ScheduleCommand::Control(s, c),
                Command::Inspect(s) => ScheduleCommand::Inspect(s),
            };
            submit(command).await
        }
        .await;
        driver.write().report(run, result.err());
    });
}

#[component]
pub(crate) fn Controls(
    g: Generation,
    snapshot: Snapshot,
    language: Language,
    discovery: Report,
    disabled: bool,
) -> Element {
    let l = language.pipeline();
    let disabled = disabled || snapshot.automated;
    use axiom_engine::profiles::Slot;
    let worker = g
        .plan()
        .into_iter()
        .flat_map(|plan| &plan.tasks)
        .filter(|task| execution::writer(task).is_some())
        .map(|task| {
            format!(
                "{} · {}",
                task.id,
                crate::agents::task_choice(language, &g, task)
            )
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let fix = crate::agents::selection(language, &g, Slot::Worker, true);
    let reviewer = crate::agents::selection(language, &g, Slot::Reviewer, false);
    let has_writer = g
        .plan()
        .is_some_and(|p| p.tasks.iter().any(|t| execution::writer(t).is_some()));
    let mut resources = use_signal(String::new);
    let driver = use_context::<Signal<Driver>>();
    let mut consent = use_signal(|| false);
    let send = EventHandler::new(move |cmd| dispatch(driver, cmd));
    let online = crate::workspace::ready(discovery);
    let problem = driver.read().command_failures.get(&g.input.run).copied();
    rsx! {
        if g.workspace.as_ref().is_some_and(|w| w.registrations.iter().any(|r| r.registration.profile.is_some())) {
            coverage::Panel { key: "{g.input.run}", language, run:g.input.run }
        }
        if snapshot.schedule.is_none() && let Some(error)=problem {
            p{role:"alert",class:"notice",{language.schedule_error(error)}}
        }
        if let Some(s)=snapshot.schedule.clone() {
            ScheduleControls { snapshot:snapshot.clone(), language,discovery,disabled }
            if has_writer && let Some(view) = snapshot.review {
                {{
                    let run=s.run;
                    let sequence=s.sequence;
                    let finished=s.status()==axiom_engine::history::Status::Finished;
                    let revision=view.current.as_ref().map_or(0,|r|r.revision);
                    let reviewing=driver.read().reviewing.contains(&run);
                    rsx!{
                        review::Panel { schedule:s, eligibility:snapshot.eligibility, view, language, discovery, reviewer, worker:fix, disabled }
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
        }else if !execution::supported(&g){
            small{ {l.adapter} }
        }else if let Some(message)=snapshot.eligibility.message(language){
            p{role:"status",class:"notice", "{message}" }
        }else{
            div{class:"plan-actions pipeline-bar",
                label{{l.resources} input{r#type:"text",id:"worker-resources",placeholder:"B=port:8101, C=port:8102",disabled,value:resources(),oninput:move|e|{consent.set(false);resources.set(e.value())}}}
                label{class:"plan-check",input{r#type:"checkbox",id:"worker-consent",checked:consent(),disabled,onchange:move|e|consent.set(e.checked())}
                    if has_writer {{l.consent}" · {worker}"} else {{l.checks_consent}} }
                button{id:"start-schedule",class:"primary",disabled:disabled||!online||!consent(),onclick:move|_|{
                    if *consent.peek(){consent.set(false);send.call(Command::Enqueue(Box::new(g.clone()),resources()));}
                },{l.run}}
            }
        }
    }
}

#[component]
pub(crate) fn ScheduleControls(
    snapshot: Snapshot,
    language: Language,
    discovery: Report,
    #[props(default)] disabled: bool,
) -> Element {
    let disabled = disabled || snapshot.automated;
    let Some(s) = snapshot.schedule else {
        return rsx! {};
    };
    let l = language.pipeline();
    let driver = use_context::<Signal<Driver>>();
    let send = EventHandler::new(move |cmd| dispatch(driver, cmd));
    let online = crate::workspace::ready(discovery);
    let problem = driver.read().command_failures.get(&s.run).copied();
    let status = crate::lifecycle::status();
    let worker_problem = snapshot.operation.and_then(|op| {
        driver
            .read()
            .worker_failures
            .get(&(s.run, op))
            .copied()
            .or_else(|| {
                status
                    .read()
                    .as_ref()?
                    .failures
                    .iter()
                    .find_map(|&(run, operation, error)| {
                        (s.run == run && op == operation).then_some(error)
                    })
            })
    });
    rsx! {
        if let Some(error)=problem {p{role:"alert",class:"notice",{language.schedule_error(error)}}}
        if worker_problem != problem && let Some(error)=worker_problem {
            p{role:"alert",class:"notice",{language.schedule_error(error)}}
        }
        {{
            let active=s.tasks.iter().any(|t|matches!(t.state,TaskState::Active(_)));
            let pending=s.tasks.iter().any(|t|matches!(t.state,TaskState::Queued(_)));
            let paused=s.state==State::Paused;
            let fenced=snapshot.verification.as_ref().is_some_and(|v|matches!(v.blocked,
                Some(axiom_infrastructure::verification::Block::Expired|axiom_infrastructure::verification::Block::Revoked)));
            let cancel=s.clone();
            let action=s.clone();
            let retries=if s.state!=State::Cancelled && snapshot.review.as_ref().is_some_and(|v|v.current.is_none()){
                s.tasks.iter().filter(|t|t.state==TaskState::Failed && (
                    (s.derived.is_empty() && t.operation==snapshot.operation) || (!s.derived.is_empty() && s.retry_preserves_dependencies(&t.id))
                )).filter_map(|t| {
                    let integrated = snapshot.verification.as_ref()
                        .filter(|view| view.operation.is_some() && view.operation == t.operation);
                    if integrated.is_some_and(|view| !view.can_retry) {
                        return None;
                    }
                    Some((t.id.clone(),s.derived.get(&t.id).cloned(),integrated.is_some()))
                }).collect::<Vec<_>>()
            }else{vec![]};
            let inspect=s.clone();
            rsx!{
                div{class:"plan-actions pipeline-bar",
                    strong {role:"status", {l.execution} " · " {s.tasks.iter().filter(|t|t.state==TaskState::Succeeded).count().to_string()} " / {s.tasks.iter().filter(|t|t.state!=TaskState::Superseded).count()}"}
                    if (pending||active) && let Some(message)=snapshot.eligibility.message(language) {span {role:"status", "{message}"}}
                    if s.state==State::Cancelled && active {
                        span{ {l.cancel_requested} }
                    } else if paused {span{ {l.paused} }}
                    if (active||pending) && s.state!=State::Cancelled {
                        if !paused || !fenced {
                            button {id:"pause-schedule",onclick:move |_|send.call(Command::Control(action.clone(),if paused{Control::Resume}else{Control::Pause})),
                                if paused {{l.resume}}else{{l.pause}}
                            }
                        }
                        button {id:"cancel-schedule",onclick:move |_|send.call(Command::Control(cancel.clone(),Control::Cancel)), {l.cancel} }
                    }
                    for (id,owner,integrated) in retries {
                        {{
                            let retry=s.clone();
                            let writer=owner.is_none()&&!integrated;
                            let label=if integrated {language.verification().retry} else {l.retry};
                            let suffix=owner.map(|task|format!(" · {task}")).unwrap_or_default();
                            rsx!{
                                if snapshot.exhausted_retries.contains(&id) {
                                    span { key:"{id}", role:"status", {language.schedule_error(Error::Limit)}, "{suffix}" }
                                } else {
                                    button {key:"{id}",id:writer.then_some("retry-schedule"),disabled:disabled||(writer&&!online),
                                        onclick:move |_|send.call(Command::Control(retry.clone(),Control::Retry(id.clone()))),
                                        "{label}{suffix}"
                                    }
                                }
                            }
                        }}
                    }
                    if active || pending {
                        button {id:"inspect-schedule",disabled:disabled||!online,onclick:move |_|send.call(Command::Inspect(inspect.clone())), {l.inspect} }
                    }
                }
            }
        }}
        if let Some(view)=snapshot.verification {
            verification::Panel {
                key:"{view.run}-{view.sequence}-{view.operation:?}", language, view, disabled, discovery
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::clarification::Error as ProviderError;

    #[test]
    fn pending_worker_discovery_neither_claims_a_failure_nor_enables_consent() {
        use UseResourceState::{Pending, Ready};
        let blocked = TaskState::Queued(Some(Blocked::Unavailable));
        for language in [Language::English, Language::Italian] {
            for (discovery, workers) in [(Pending, Ready), (Ready, Pending), (Pending, Pending)] {
                for previous in [
                    None,
                    Some(Ok(Provider::local(1))),
                    Some(Err(Error::Offline)),
                ] {
                    let (status, pool) = Eligibility::project(discovery, workers, previous);
                    assert_eq!(pool.capacity, 0);
                    let checking = status.message(language).unwrap();
                    assert_ne!(checking, language.schedule_error(Error::Offline));
                    assert_eq!(status.label(language, blocked), checking);
                    assert_ne!(status.label(language, TaskState::Succeeded), checking);
                    assert_ne!(
                        status.label(language, TaskState::Queued(Some(Blocked::Dependency))),
                        checking
                    );
                }
            }
            let (offline, _) = Eligibility::project(Ready, Ready, Some(Err(Error::Offline)));
            assert_eq!(
                offline.message(language),
                Some(language.schedule_error(Error::Offline))
            );
            assert_eq!(
                offline.label(language, blocked),
                crate::messages::pipeline::label(language, blocked)
            );
            let (ready, pool) = Eligibility::project(Ready, Ready, Some(Ok(Provider::local(1))));
            assert_eq!(ready.message(language), None);
            assert_eq!(pool.capacity, 1);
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
}
