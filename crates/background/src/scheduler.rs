//! One profile-wide owner for outstanding leases, fresh grants and checks.
use crate::{Context, ScheduleCommand, recovery};
use axiom_engine::{
    clarification::Error as ProviderError,
    feature::Error as WorkerError,
    ids::{OperationId, RequestId, RunId},
    scheduler::{Error, Launch, Observation, Provider, TaskState},
};
use axiom_infrastructure::{
    worker::{self, Step},
    worktree_root,
};
use axiom_providers::WorkerCli;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard},
    task::{Id, JoinSet},
};

type Outcome = Result<Observation, Error>;
type Failure = (RunId, OperationId, Error);

#[derive(Default)]
pub(crate) struct Driver {
    state: Mutex<State>,
    // Serialize the short durable reserve/mark-starting boundary with
    // operator fencing, without holding any lock over an external effect.
    granting: AsyncMutex<()>,
    // Scheduler transitions and original-status reads can both settle a
    // worker. Serialize the whole transition for that grant, not its siblings.
    workers: Mutex<BTreeMap<OperationId, Weak<AsyncMutex<()>>>>,
    admissions: Notify,
}

#[derive(Default)]
struct State {
    working: bool,
    requested: bool,
    starting: BTreeSet<OperationId>,
    failures: BTreeMap<(RunId, OperationId), Error>,
    error: Option<Error>,
}

impl State {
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

    fn worker_result(&mut self, run: RunId, op: OperationId, result: Outcome) {
        self.starting.remove(&op);
        match result {
            Err(error) => {
                self.failures.insert((run, op), error);
            }
            Ok(Observation::Unknown) => {}
            Ok(_) => {
                self.failures.remove(&(run, op));
            }
        }
    }
}

impl Driver {
    pub(crate) fn worker_lock(&self, operation: OperationId) -> Arc<AsyncMutex<()>> {
        let mut locks = self.workers.lock().unwrap();
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(&operation).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        locks.insert(operation, Arc::downgrade(&lock));
        lock
    }

    pub(crate) async fn claim_inspection(
        &self,
        operation: OperationId,
    ) -> Result<OwnedMutexGuard<()>, Error> {
        // A newly reserved grant belongs to its launcher even before the
        // spawned task is polled. Never wait behind a running foreground job.
        let _grant = self.granting.lock().await;
        if self.state.lock().unwrap().starting.contains(&operation) {
            return Err(Error::Stale);
        }
        self.worker_lock(operation)
            .try_lock_owned()
            .map_err(|_| Error::Stale)
    }

    pub(crate) fn record(&self, run: RunId, op: OperationId, result: Outcome) {
        self.state.lock().unwrap().worker_result(run, op, result);
    }

    pub(crate) fn storage_failure(&self) {
        self.state.lock().unwrap().error = Some(Error::Storage);
    }

    pub(crate) fn wake(&self) {
        let mut state = self.state.lock().unwrap();
        state.requested = true;
        state.working = true;
        self.admissions.notify_one();
    }

    pub(crate) fn working(&self) -> bool {
        self.state.lock().unwrap().working
    }

    pub(crate) fn diagnostics(&self) -> (Vec<Failure>, Option<Error>) {
        let state = self.state.lock().unwrap();
        (
            state
                .failures
                .iter()
                .map(|(&(run, op), &error)| (run, op, error))
                .collect(),
            state.error,
        )
    }
}
pub fn worker_error(error: WorkerError) -> Error {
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

pub(crate) async fn worker() -> Result<WorkerCli, Error> {
    recovery::local()
        .await
        .map(|cli| cli.worker())
        .map_err(|_| Error::Offline)
}

pub(crate) async fn dispatch(
    ctx: &Context,
    request: RequestId,
    command: ScheduleCommand,
) -> Result<(), Error> {
    let driver = ctx.driver();
    let db = &ctx.db;
    match command {
        ScheduleCommand::Enqueue(g, requirements) => {
            worker().await?.pool().await?;
            db.enqueue_local(request, &g, requirements, true).await?;
        }
        ScheduleCommand::Control(s, c) => db.control(request, &s, c).await?,
        ScheduleCommand::Inspect(s) => {
            let _guard = driver.granting.lock().await;
            // Re-read the validated scope flags, which are projections only.
            let snapshot = db
                .schedule(s.run, &Provider::default())
                .await?
                .ok_or(Error::Stale)?;
            let recover: Vec<_> = {
                let state = driver.state.lock().unwrap();
                snapshot
                    .tasks
                    .iter()
                    .filter_map(|t| state.recoverable(t.state))
                    .collect()
            };
            for op in db.reconcile_prelaunch(request, &s, &recover).await? {
                driver.state.lock().unwrap().failures.remove(&(s.run, op));
            }
        }
        ScheduleCommand::Revalidate(run, op) => {
            return match db.revalidate_worker(run, op).await {
                Ok(true) => Ok(()),
                other => {
                    ctx.changed();
                    Err(other.err().map(worker_error).unwrap_or(Error::Worker))
                }
            };
        }
    }
    ctx.wake_workers();
    Ok(())
}

pub(crate) async fn run(ctx: Context) {
    let driver = ctx.driver();
    while !ctx.stopping() {
        match recovery::startup(&ctx).await {
            Ok(()) => break,
            Err(error) => {
                driver.state.lock().unwrap().error = Some(error);
                ctx.changed();
                tokio::select! {
                    _ = driver.admissions.notified() => {}
                    _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                }
            }
        }
    }
    ctx.reconciled();
    ctx.wake_workers();
    while !ctx.stopping() {
        driver.admissions.notified().await;
        loop {
            let requested = {
                let mut state = driver.state.lock().unwrap();
                state.working = state.requested && !ctx.stopping();
                state.requested = false;
                state.working
            };
            ctx.changed();
            if !requested {
                break;
            }
            let result = scan(&ctx).await;
            let mut state = driver.state.lock().unwrap();
            state.error = result.err();
            state.starting.clear();
        }
    }
}

async fn scan(ctx: &Context) -> Result<(), Error> {
    if !ctx.db.has_worker_work().await? {
        return Ok(());
    }
    let cli = match recovery::local().await {
        Ok(cli) => Some(cli.worker()),
        Err(error) => {
            recovery::offline_workers(ctx, error).await?;
            None
        }
    };
    coordinate(ctx, cli.as_ref()).await?;
    if cli.is_none() && ctx.db.has_worker_work().await? {
        return Err(Error::Offline);
    }
    Ok(())
}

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

async fn coordinate(ctx: &Context, cli: Option<&WorkerCli>) -> Result<(), Error> {
    #[derive(Clone, Copy)]
    enum Mode {
        Start,
        Inspect,
        Recover,
    }

    let db = &ctx.db;
    let root = worktree_root(&ctx.profile)
        .await
        .map_err(|_| Error::Storage)?;
    let driver = ctx.driver();
    let admissions = &driver.admissions;
    let queue = |batch: &mut Batch, launch: Launch, mode: Mode| {
        let (db, cli, root) = (db.clone(), cli.cloned(), root.clone());
        let owner = (launch.generation.input.run, launch.lease.operation);
        let lock = driver.worker_lock(owner.1);
        let handle = batch.jobs.spawn(async move {
            let _worker = lock.lock_owned().await;
            let step = match mode {
                Mode::Start => Step::Start(&root),
                Mode::Recover => Step::Recover,
                Mode::Inspect => Step::Inspect,
            };
            let result = match cli {
                Some(cli) => worker::drive(&db, &launch, cli, step).await,
                None => {
                    worker::drive(
                        &db,
                        &launch,
                        recovery::Offline(ProviderError::Unavailable),
                        step,
                    )
                    .await
                }
            };
            if !matches!(result, Ok(Observation::Running | Observation::Succeeded)) {
                db.interrupt_automation(owner.0)
                    .await
                    .map_err(worker_error)?;
            }
            recovery::worker_result(&db, &launch, result).await?;
            result.map_err(worker_error)
        });
        batch.owners.insert(handle.id(), owner);
    };
    let admit = async |batch: &mut Batch| {
        if ctx.stopping() || ctx.paused().await {
            return Ok(Provider::default());
        }
        let pool = match cli {
            Some(cli) => cli.pool().await.ok(),
            None => None,
        };
        while !ctx.stopping() {
            let _guard = driver.granting.lock().await;
            let grant = match &pool {
                Some(pool) => db.reserve(pool).await?,
                None => db.reserve_delivery_check().await?,
            };
            let Some(launch) = grant else {
                break;
            };
            driver
                .state
                .lock()
                .unwrap()
                .starting
                .insert(launch.lease.operation);
            queue(batch, launch, Mode::Start);
            ctx.changed();
        }
        Ok::<_, Error>(pool.unwrap_or_default())
    };
    let mut delay = 3;
    while !ctx.stopping() {
        let mut batch = Batch::default();
        let mode = if ctx.paused().await {
            Mode::Recover
        } else {
            Mode::Inspect
        };
        for launch in db.active().await? {
            if cli.is_some() && launch.evidence_valid() {
                queue(&mut batch, launch, mode);
            }
        }
        let mut pool = admit(&mut batch).await;
        let mut running = false;
        let mut released = false;
        while !batch.jobs.is_empty() {
            let Some((id, result)) = batch.next(admissions).await else {
                // A notification permits another admission scan only. Drain
                // all owned jobs even when SQLite or a provider fails.
                if pool.is_ok() {
                    pool = admit(&mut batch).await;
                }
                continue;
            };
            let (run, op) = batch.owners.remove(&id).ok_or(Error::Worker)?;
            driver.record(run, op, result);
            ctx.changed();
            match result {
                Ok(Observation::Running) => running = true,
                Ok(Observation::Unknown) | Err(_) => {}
                Ok(_) => {
                    released = true;
                    if !batch.jobs.is_empty() && pool.is_ok() {
                        pool = admit(&mut batch).await;
                    }
                }
            }
        }
        let pool = pool?;
        if ctx.stopping() {
            break;
        }
        if !released {
            if !running && (ctx.paused().await || !db.waiting_for_capacity(&pool).await?) {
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::scheduler::Lease;

    #[tokio::test]
    async fn status_check_and_worker_transition_exclude_only_the_same_grant() {
        let driver = Driver::default();
        let op = OperationId::new();
        let pending = driver.claim_inspection(op).await.unwrap();
        let scheduler = driver.worker_lock(op);
        assert!(scheduler.try_lock().is_err());
        assert!(driver.claim_inspection(OperationId::new()).await.is_ok());
        drop(pending);
        let transition = scheduler.lock().await;
        assert!(matches!(
            driver.claim_inspection(op).await,
            Err(Error::Stale)
        ));
        drop(transition);
        driver.state.lock().unwrap().starting.insert(op);
        assert!(matches!(
            driver.claim_inspection(op).await,
            Err(Error::Stale)
        ));
        driver.state.lock().unwrap().starting.clear();
        assert!(driver.claim_inspection(op).await.is_ok());
    }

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
    fn unrelated_waiters_and_starts_do_not_block_recovery_after_restart() {
        let mut driver = State {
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
