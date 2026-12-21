//! Reconcile the original receipts before the scheduler grants new work.
use crate::Context;
use axiom_engine::{
    clarification::{self, Clarification, Error as ProviderError, ProjectId},
    delivery,
    execution::WorkerThreads,
    feature::{self, AgentStatus, Feature, FeatureThreads, LaunchError},
    ids::RequestId,
    implementation::{Stage, inspect_local_exact},
    planning::{self, Planner},
    provider::DiscoveryError,
    scheduler::{Error, Launch, Observation},
};
use axiom_infrastructure::{
    Git, Github, SqliteJournal, integration,
    recovery::{Cause, Notice, Pending, Target, verify_candidate_base},
    worker::{self, Step},
};
use axiom_providers::{LocalCli, T3};

pub async fn startup(ctx: &Context) -> Result<(), Error> {
    let pending = ctx.db.pending_recovery().await?;
    if ctx.stopping() {
        return Ok(());
    }
    let provider = if pending.iter().any(needs_provider) {
        local_result(T3.for_recovery().await)
    } else {
        Err(ProviderError::Unavailable)
    };
    for operation in pending {
        if ctx.stopping() {
            return Ok(());
        }
        observe(&ctx.db, operation, provider.clone()).await?;
        ctx.changed();
    }
    for (run, operation) in ctx.db.recovery_evidence().await? {
        if ctx.stopping() {
            break;
        }
        // A changed predecessor revokes its dependents in the same journal
        // transaction. A later check of that now-stale grant is harmless.
        if ctx.db.revalidate_worker(run, operation).await == Err(feature::Error::Storage) {
            return Err(Error::Storage);
        }
    }
    Ok(())
}

pub async fn refresh(ctx: &Context, target: Target) -> Result<(), Error> {
    let _worker = if let Target::Worker(_, operation) = target {
        Some(ctx.driver().claim_inspection(operation).await?)
    } else {
        None
    };
    let _clarification = if matches!(target, Target::Clarification(..)) {
        Some(ctx.clarification.try_acquire().map_err(|_| Error::Stale)?)
    } else {
        None
    };
    let _run = if let Target::Review(run, _) | Target::Planning(run, _, _) = target {
        Some(ctx.runs.claim(run).map_err(|_| Error::Stale)?)
    } else {
        None
    };
    let _implementation = if matches!(target, Target::Implementation(_) | Target::Draft(_)) {
        Some(
            ctx.implementation
                .clone()
                .try_acquire_owned()
                .map_err(|_| Error::Stale)?,
        )
    } else {
        None
    };
    let mut selected = None;
    for operation in ctx.db.pending_recovery().await? {
        if operation.target()? == target {
            selected = Some(operation);
            break;
        }
    }
    let Some(operation) = selected else {
        // A late status check must never double as a dismissal of a
        // terminal diagnostic. Resolved targets are already hidden by SQL.
        return Err(Error::Stale);
    };
    let provider = if needs_provider(&operation) {
        local_result(T3.for_recovery().await)
    } else {
        Err(ProviderError::Unavailable)
    };
    if ctx.stopping() {
        return Err(Error::Offline);
    }
    observe(&ctx.db, operation, provider).await
}

/// Project a runtime failure only after its original intent was recorded.
/// A lost notice cannot change the result of the command or authorize a retry.
pub(crate) async fn note(ctx: &Context, matches: impl Fn(&Pending) -> bool, cause: Cause) {
    let Ok(pending) = ctx.db.pending_recovery().await else {
        return;
    };
    for operation in pending.into_iter().filter(matches) {
        let cause = match &operation {
            Pending::Implementation(run) => checkout_cause(run).unwrap_or(cause),
            Pending::Draft(_) | Pending::Publication(_) => Cause::UnconfirmedDelivery,
            _ => cause,
        };
        if let Ok(notice) = operation.notice(&ctx.db, cause).await
            && ctx.db.save_recovery_notice(&notice).await.is_ok()
        {
            ctx.changed();
        }
    }
}

pub(crate) fn planning_problem(error: &planning::Error) -> Option<Cause> {
    match error {
        planning::Error::Provider(error) => provider_problem(*error),
        planning::Error::Storage => Some(Cause::OriginalSession),
        _ => None,
    }
}

pub(crate) fn provider_problem(error: ProviderError) -> Option<Cause> {
    match error {
        ProviderError::InvalidInput | ProviderError::Stale | ProviderError::Limit => None,
        _ => Some(error.into()),
    }
}

pub(crate) fn feature_problem(error: feature::Error) -> Option<Cause> {
    use feature::Error as E;
    match error {
        E::Stale | E::Busy | E::InvalidInput => None,
        E::Provider(error) => provider_problem(error),
        E::Unowned | E::Git | E::InvalidCandidate => Some(Cause::CheckoutChanged),
        _ => Some(Cause::OriginalSession),
    }
}

pub(crate) async fn offline_workers(ctx: &Context, error: ProviderError) -> Result<(), Error> {
    for launch in ctx.db.active().await? {
        if ctx.stopping() {
            return Ok(());
        }
        let _worker = ctx
            .driver()
            .worker_lock(launch.lease.operation)
            .lock_owned()
            .await;
        observe(&ctx.db, Pending::Worker(Box::new(launch)), Err(error)).await?;
    }
    Ok(())
}

fn needs_provider(operation: &Pending) -> bool {
    match operation {
        Pending::Draft(_) | Pending::Publication(_) => false,
        Pending::Worker(launch) => {
            launch.evidence_valid() && launch.task.target == axiom_engine::linked::Target::Local
        }
        Pending::Implementation(run) => {
            run.phase == feature::Phase::Launching || agent_running(run)
        }
        _ => true,
    }
}

pub(crate) async fn local() -> Result<LocalCli, ProviderError> {
    local_result(T3.local().await)
}

#[test]
fn discovery_rejections_preserve_the_diagnostic_before_recovery_admission() {
    for (failure, expected) in [
        (DiscoveryError::InvalidOutput, ProviderError::Unexpected),
        (DiscoveryError::Denied, ProviderError::Denied),
        (DiscoveryError::Timeout, ProviderError::Timeout),
    ] {
        assert_eq!(local_result(Err(failure)).err(), Some(expected));
    }
}

fn local_result(
    result: Result<(axiom_engine::provider::Discovery, Option<LocalCli>), DiscoveryError>,
) -> Result<LocalCli, ProviderError> {
    let (_, cli) = result.map_err(|error| match error {
        DiscoveryError::Timeout => ProviderError::Timeout,
        DiscoveryError::Denied => ProviderError::Denied,
        DiscoveryError::InvalidOutput => ProviderError::Unexpected,
        _ => ProviderError::Unavailable,
    })?;
    cli.ok_or(ProviderError::Unavailable)
}

async fn observe(
    db: &SqliteJournal,
    operation: Pending,
    provider: Result<LocalCli, ProviderError>,
) -> Result<(), Error> {
    let cause = match &operation {
        Pending::Clarification(run) => {
            let result = match provider {
                Ok(threads) => {
                    Clarification {
                        journal: db.clone(),
                        threads,
                    }
                    .inspect_exact(run)
                    .await
                }
                Err(error) => {
                    if matches!(
                        run.phase,
                        clarification::Phase::Asking | clarification::Phase::Finishing
                    ) {
                        clarification::Journal::record_inspection(db, run, false)
                            .await
                            .map_err(|_| Error::Storage)?;
                    }
                    Err(error)
                }
            };
            provider_result(result)?
        }
        Pending::Planning(plan) => {
            let result = match provider {
                Ok(threads) => {
                    Planner {
                        journal: db.clone(),
                        threads,
                    }
                    .inspect_exact(plan)
                    .await
                }
                Err(error) => {
                    if plan.state == planning::State::Running {
                        planning::Journal::record_inspection(db, plan, false)
                            .await
                            .map_err(|_| Error::Storage)?;
                    }
                    Err(planning::Error::Provider(error))
                }
            };
            match result {
                Err(planning::Error::Storage) => return Err(Error::Storage),
                Err(planning::Error::Provider(error)) => provider_result::<()>(Err(error))?,
                Ok(_) => None,
                Err(_) => Some(Cause::OriginalSession),
            }
        }
        Pending::Implementation(run) => inspect_feature(db, run, provider).await?,
        Pending::Draft(run) => inspect_draft(db, run).await?,
        Pending::Worker(launch) => {
            return if launch.task.target != axiom_engine::linked::Target::Local {
                save_worker(db, launch, Some(Cause::LinkedTarget)).await
            } else if !launch.evidence_valid() {
                save_worker(db, launch, Some(Cause::OriginalSession)).await
            } else {
                let result = match provider {
                    Ok(cli) => worker::drive(db, launch, cli.worker(), Step::Recover).await,
                    Err(error) => worker::drive(db, launch, Offline(error), Step::Recover).await,
                };
                worker_result(db, launch, result).await
            };
        }
        Pending::Review(review) => {
            let result = match provider {
                Ok(cli) => {
                    db.inspect_review_at(
                        review.candidate().run,
                        &cli,
                        RequestId::new(),
                        review.revision,
                    )
                    .await
                }
                Err(error) => Err(feature::Error::Provider(error)),
            };
            feature_result(result)?
        }
        Pending::Publication(record) => match db
            .refresh_publication(
                record.destination.run,
                record.destination.repository,
                RequestId::new(),
                Some(record.revision),
                &Github,
            )
            .await
        {
            Ok(restored) => restored.pending().then_some(Cause::UnconfirmedDelivery),
            Err(feature::Error::Storage) => return Err(Error::Storage),
            Err(_) => Some(Cause::UnconfirmedDelivery),
        },
    };
    if let Some(cause) = cause {
        db.save_recovery_notice(&operation.notice(db, cause).await?)
            .await
    } else {
        db.clear_recovery_notice(operation.target()?).await
    }
}

async fn inspect_draft(
    db: &SqliteJournal,
    original: &feature::Run,
) -> Result<Option<Cause>, Error> {
    // Local candidate revalidation may advance the same feature revision.
    // Read back only if the saved delivery itself is still identical.
    let current = feature::Journal::current(db)
        .await
        .map_err(|_| Error::Storage)?;
    let Some(run) = current.filter(|r| r.id == original.id && r.delivery == original.delivery)
    else {
        return Ok(None);
    };
    match delivery::recover_receipt(db, &Github, run.revision).await {
        Ok(restored) => Ok(restored
            .delivery
            .is_some_and(|d| d.pending())
            .then_some(Cause::DeliveryReady)),
        Err(feature::Error::Storage) => Err(Error::Storage),
        Err(_) => Ok(Some(Cause::UnconfirmedDelivery)),
    }
}

fn provider_result<T>(result: Result<T, ProviderError>) -> Result<Option<Cause>, Error> {
    match result {
        Ok(_) => Ok(None),
        Err(ProviderError::Storage | ProviderError::NewerSchema) => Err(Error::Storage),
        Err(error) => Ok(Some(error.into())),
    }
}

fn feature_result<T>(result: Result<T, feature::Error>) -> Result<Option<Cause>, Error> {
    match result {
        Ok(_) => Ok(None),
        Err(feature::Error::Storage) => Err(Error::Storage),
        Err(feature::Error::Provider(error)) => provider_result::<()>(Err(error)),
        Err(feature::Error::Unowned | feature::Error::Git | feature::Error::InvalidCandidate) => {
            Ok(Some(Cause::CheckoutChanged))
        }
        Err(_) => Ok(Some(Cause::OriginalSession)),
    }
}

fn agent_running(run: &feature::Run) -> bool {
    run.binding
        .as_ref()
        .is_some_and(|binding| binding.status == AgentStatus::Running)
}

async fn inspect_feature(
    db: &SqliteJournal,
    run: &feature::Run,
    provider: Result<LocalCli, ProviderError>,
) -> Result<Option<Cause>, Error> {
    use feature::Phase;
    let (observed, cause) = match run.phase {
        Phase::Launching | Phase::Bound if agent_running(run) || run.phase == Phase::Launching => {
            let result = match provider {
                Ok(threads) => {
                    Feature {
                        journal: db.clone(),
                        git: Git,
                        threads,
                    }
                    .reconcile_session(run)
                    .await
                }
                Err(error) => {
                    Feature {
                        journal: db.clone(),
                        git: Git,
                        threads: Offline(error),
                    }
                    .reconcile_session(run)
                    .await
                }
            };
            let cause = feature_result(result.as_ref().map(drop).map_err(|error| *error))?;
            (result.ok(), cause)
        }
        Phase::Preparing | Phase::Registering | Phase::Removing => {
            let engine = Feature {
                journal: db.clone(),
                git: Git,
                threads: Offline(ProviderError::Unavailable),
            };
            let result = engine.reconcile_exact(run).await;
            let cause = feature_result(result.as_ref().map(drop).map_err(|error| *error))?;
            (result.ok(), cause.map(|_| Cause::UnconfirmedPreparation))
        }
        _ => (None, None),
    };
    if cause.is_some() {
        return Ok(cause);
    }
    let observed = observed.as_ref().unwrap_or(run);
    if observed.cancelled && agent_running(observed) {
        return Ok(Some(Cause::CancelRequested));
    }
    if agent_running(observed) || observed.implementation.is_none() {
        return Ok(None);
    }
    if observed.completed()
        && observed
            .implementation
            .as_ref()
            .is_some_and(|work| work.stage == Stage::Worker)
        && let Some(problem) = feature_result(verify_candidate_base(observed).await)?
    {
        return Ok(Some(problem));
    }
    let result = inspect_local_exact(db, &Git, observed).await;
    if let Some(cause) = feature_result(result.as_ref().map(drop).map_err(|error| *error))? {
        return Ok(Some(cause));
    }
    Ok(result.ok().and_then(|run| {
        checkout_cause(&run).or_else(|| {
            (run.completed()
                && run
                    .implementation
                    .as_ref()
                    .is_some_and(|work| matches!(work.stage, Stage::Worker | Stage::Committed)))
            .then_some(Cause::VerificationReady)
        })
    }))
}

fn checkout_cause(run: &feature::Run) -> Option<Cause> {
    match run.implementation.as_ref()?.stage {
        Stage::Committing => Some(Cause::UnconfirmedCommit),
        Stage::Testing => Some(Cause::InterruptedCheck),
        Stage::Stale => Some(Cause::CheckoutChanged),
        _ => None,
    }
}

async fn save_worker(
    db: &SqliteJournal,
    launch: &Launch,
    cause: Option<Cause>,
) -> Result<(), Error> {
    if let Some(cause) = cause {
        db.save_recovery_notice(&Notice::worker(launch, cause))
            .await
    } else {
        db.clear_recovery_notice(Target::Worker(
            launch.generation.input.run,
            launch.lease.operation,
        ))
        .await
    }
}

pub(crate) async fn worker_result(
    db: &SqliteJournal,
    launch: &Launch,
    result: Result<Observation, feature::Error>,
) -> Result<(), Error> {
    let cause = match result {
        Ok(Observation::Running) if launch.lease.cancel_requested => Some(Cause::CancelRequested),
        Ok(Observation::Failed) => db
            .worker_run(launch.lease.operation)
            .await
            .map_err(|_| Error::Storage)?
            .as_ref()
            .and_then(checkout_cause),
        Ok(Observation::Unknown) | Err(feature::Error::Uncertain) => {
            let op = launch.lease.operation;
            let worker = db.worker_run(op).await.map_err(|_| Error::Storage)?;
            let record = db.integration(op).await.map_err(|_| Error::Storage)?;
            match record.map(|r| r.phase) {
                Some(integration::Phase::Checking) => Some(Cause::InterruptedCheck),
                Some(integration::Phase::Composing | integration::Phase::Preparing) => {
                    Some(Cause::UnconfirmedPreparation)
                }
                _ => match worker {
                    Some(run) if run.completed() => checkout_cause(&run).or_else(|| {
                        run.implementation
                            .as_ref()
                            .is_some_and(|work| {
                                matches!(work.stage, Stage::Worker | Stage::Committed)
                            })
                            .then_some(Cause::WorkerReady)
                    }),
                    Some(run) if run.phase == feature::Phase::Launching => {
                        Some(Cause::OriginalSession)
                    }
                    Some(_) | None => Some(Cause::UnconfirmedPreparation),
                },
            }
        }
        _ => feature_result(result)?,
    };
    save_worker(db, launch, cause).await
}

// Reads of Git receipts still work when the original T3 route is unavailable.
pub(crate) struct Offline(pub(crate) ProviderError);

impl WorkerThreads for Offline {
    fn for_grant(self, _: &Launch) -> Result<Self, axiom_engine::clarification::Error> {
        Ok(self)
    }
}

impl FeatureThreads for Offline {
    async fn register(&self, _: &feature::Run) -> Result<ProjectId, ProviderError> {
        Err(self.0)
    }

    async fn launch(&self, _: &feature::Run, _: &str) -> Result<feature::Binding, LaunchError> {
        Err(LaunchError::Unsent(self.0))
    }

    async fn find(&self, _: &feature::Run) -> Result<Option<feature::Binding>, ProviderError> {
        Err(self.0)
    }
}
