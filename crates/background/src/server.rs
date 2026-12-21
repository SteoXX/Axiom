use crate::{
    Error, HANDSHAKE, Status,
    protocol::{self, Answer, Command, Request, Response, VERSION},
    scheduler::{self, Driver},
    transport, workflows,
};
use axiom_engine::{ids::RequestId, scheduler::Error as ScheduleError};
use axiom_infrastructure::SqliteJournal;
use axiom_providers::WorkerCli;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
    },
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::Notify,
    task::JoinSet,
    time::timeout,
};
use tokio_util::task::TaskTracker;

struct State {
    instance: RequestId,
    revision: AtomicU64,
    busy: AtomicUsize,
    reconciling: AtomicBool,
    stopping: AtomicBool,
    quit: Notify,
    controls: tokio::sync::Mutex<()>,
    tails: TaskTracker,
    driver: Driver,
    supervisor: crate::setup::Supervisor,
}

#[derive(Clone)]
pub struct Context {
    pub db: SqliteJournal,
    pub profile: PathBuf,
    // The standalone implementation journal has a single current run.
    // Its owner retains the permit across the initial reply and continuation.
    pub(crate) implementation: Arc<tokio::sync::Semaphore>,
    pub(crate) clarification: Arc<tokio::sync::Semaphore>,
    pub(crate) runs: workflows::Owners,
    state: Arc<State>,
}

struct Activity(Arc<State>);

impl Drop for Activity {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, SeqCst);
        self.0.revision.fetch_add(1, SeqCst);
    }
}

impl Context {
    pub fn wake_workers(&self) {
        self.driver().wake();
        self.changed();
    }

    pub(crate) fn other_activity(&self) -> bool {
        self.state.busy.load(SeqCst) > 1
    }

    pub fn working(&self) -> bool {
        !self.stopping() && self.driver().working()
    }

    pub fn stopping(&self) -> bool {
        self.state.stopping.load(SeqCst)
    }

    pub async fn paused(&self) -> bool {
        !matches!(self.db.engine_control().await, Ok((_, false)))
    }

    /// Retain the continuation, even if the original IPC caller has gone.
    pub fn spawn(&self, fut: impl Future<Output = ()> + Send + 'static) {
        let activity = self.activity();
        self.state.tails.spawn(async move {
            let _activity = activity;
            fut.await;
        });
    }

    fn activity(&self) -> Activity {
        self.state.busy.fetch_add(1, SeqCst);
        self.changed();
        Activity(self.state.clone())
    }

    pub(crate) fn supervisor(&self) -> &crate::setup::Supervisor {
        &self.state.supervisor
    }

    pub(crate) fn driver(&self) -> &Driver {
        &self.state.driver
    }

    pub(crate) fn changed(&self) {
        self.state.revision.fetch_add(1, SeqCst);
    }

    pub(crate) fn reconciled(&self) {
        self.state.reconciling.store(false, SeqCst);
        self.changed();
    }

    async fn status(&self) -> Result<Status, Error> {
        let (control_revision, paused) =
            self.db.engine_control().await.map_err(|_| Error::Storage)?;
        let revision = self.state.revision.load(SeqCst);
        let (failures, worker_error) = self.driver().diagnostics();
        Ok(Status {
            instance: self.state.instance,
            pid: std::process::id(),
            revision,
            control_revision,
            paused,
            reconciling: self.state.reconciling.load(SeqCst),
            working: self.working(),
            busy: self.state.busy.load(SeqCst) != 0,
            failures,
            worker_error,
        })
    }

    async fn control(&self, revision: i64, paused: bool) -> Result<(), Error> {
        // The serialized quit acknowledgement is the final profile control.
        if self.stopping() {
            return Err(Error::Stopping);
        }
        self.db
            .pause_engine(revision, paused)
            .await
            .map_err(|error| {
                if error == ScheduleError::Stale {
                    Error::Stale
                } else {
                    Error::Storage
                }
            })?;
        self.changed();
        Ok(())
    }

    async fn dispatch(&self, request: Request) -> Result<Answer, Error> {
        if request.version != VERSION {
            return Err(Error::Version);
        }
        if self.stopping() {
            return Err(Error::Stopping);
        }
        if request.instance != Some(self.state.instance)
            && !(request.instance.is_none() && matches!(request.command, Command::Status))
        {
            return Err(Error::Stale);
        }
        let changes = match &request.command {
            Command::Status => return Ok(Answer::Status(self.status().await?)),
            Command::Workflow(op) => op.changes_state(),
            _ => true,
        };
        if changes
            && !self
                .db
                .claim_request(request.id)
                .await
                .map_err(|_| Error::Storage)?
        {
            return Err(Error::Uncertain);
        }
        let needs_admission = match &request.command {
            Command::Workflow(op) => op.requires_admission(),
            Command::Schedule(op) => matches!(**op, crate::ScheduleCommand::Enqueue(..)),
            _ => false,
        };
        // A boot probe can take longer than an IPC request. Do not let a
        // newer observation of the same revision race its confidence write.
        // Status, pause, cancellation and controlled shutdown stay available.
        if self.state.reconciling.load(SeqCst) {
            use axiom_engine::scheduler::Control;
            use workflows::Command as Workflow;
            let allowed = match &request.command {
                Command::Status | Command::Pause { .. } | Command::Quit { .. } => true,
                Command::Schedule(op) => matches!(
                    **op,
                    crate::ScheduleCommand::Control(_, Control::Pause | Control::Cancel)
                ),
                Command::Workflow(op) => {
                    !changes
                        || matches!(
                            **op,
                            Workflow::Implement(_, workflows::Implementation::Cancel)
                                | Workflow::Catalog(..)
                                | Workflow::Filter(..)
                                | Workflow::Preferences(..)
                                | Workflow::ActiveTime(..)
                                | Workflow::Routing(..)
                                | Workflow::Profiles(..)
                        )
                }
            };
            if !allowed {
                return Err(Error::Reconciling);
            }
        }
        if needs_admission && self.paused().await {
            return Err(Error::Paused);
        }
        if self.stopping() {
            return Err(Error::Stopping);
        }
        // Serialize service ownership changes against new work. Existing
        // continuations and scheduler batches are checked separately.
        let setup = matches!(&request.command,Command::Workflow(op) if matches!(**op,workflows::Command::Service(..)));
        let access = &self.supervisor().access;
        let _exclusive = if setup {
            let Ok(guard) = access.try_write() else {
                return Ok(Answer::Workflow(Box::new(workflows::Reply::Service(Err(
                    crate::setup::ServiceFailure::Busy,
                )))));
            };
            Some(guard)
        } else {
            None
        };
        let _shared = if !setup && changes {
            Some(access.read().await)
        } else {
            None
        };
        if self.stopping() {
            return Err(Error::Stopping);
        }
        let mut scoped = self.clone();
        if let Some(input) = request.command.input() {
            let test = ["AXIOM_DESKTOP_SMOKE", "AXIOM_TEST_AUTOMATION"]
                .iter()
                .any(|key| std::env::var_os(key).is_some_and(|v| v == "1"));
            scoped.db = scoped.db.with_input(request.id, input, test);
        }
        match request.command {
            Command::Status => unreachable!(),
            Command::Pause { revision, paused } => {
                let _guard = self.state.controls.lock().await;
                self.control(revision, paused).await?;
                if !paused {
                    self.wake_workers();
                }
                Ok(Answer::Status(self.status().await?))
            }
            Command::Quit { revision } => {
                let _guard = self.state.controls.lock().await;
                self.control(revision, true).await?;
                self.stop();
                Ok(Answer::Done)
            }
            Command::Schedule(command) => {
                scheduler::dispatch(&scoped, request.id, *command).await?;
                Ok(Answer::Done)
            }
            Command::Workflow(command) => {
                let _activity = changes.then(|| self.activity());
                let result = workflows::dispatch(&scoped, request.id, *command).await;
                Ok(Answer::Workflow(Box::new(result)))
            }
        }
    }

    fn stop(&self) {
        self.state.stopping.store(true, SeqCst);
        self.state.quit.notify_one();
        self.driver().wake();
    }

    async fn handle(&self, mut stream: impl AsyncRead + AsyncWrite + Unpin) {
        let Ok(Ok(request)) = timeout(HANDSHAKE, protocol::receive::<Request>(&mut stream)).await
        else {
            return;
        };
        // Once accepted, ownership does not depend on the response channel.
        let response = Response {
            version: VERSION,
            id: request.id,
            result: self.dispatch(request).await,
        };
        let _ = timeout(HANDSHAKE, protocol::send(&mut stream, &response)).await;
    }
}

pub(crate) async fn run(path: &Path) -> Result<(), Error> {
    let profile = transport::profile(path).await?;
    let Some(_owner) = transport::lock(&profile)? else {
        return Ok(());
    };
    let supervisor = crate::setup::Supervisor::init(&profile).await?;
    let db = SqliteJournal::open(&profile)
        .await
        .map_err(|_| Error::Storage)?
        .with_start_profile(|| Box::pin(WorkerCli::start_profile()));
    db.expire_automation().await?;
    let mut listener = transport::Listener::bind(&profile)?;
    let instance = db.instance();
    let ctx = Context {
        db,
        profile,
        implementation: Arc::new(tokio::sync::Semaphore::new(1)),
        clarification: Arc::new(tokio::sync::Semaphore::new(1)),
        runs: Default::default(),
        state: Arc::new(State {
            instance,
            revision: AtomicU64::new(0),
            busy: AtomicUsize::new(0),
            reconciling: AtomicBool::new(true),
            stopping: AtomicBool::new(false),
            quit: Notify::new(),
            controls: tokio::sync::Mutex::new(()),
            tails: TaskTracker::new(),
            driver: Driver::default(),
            supervisor,
        }),
    };
    let coordinator = tokio::spawn(scheduler::run(ctx.clone()));
    let mut requests = JoinSet::new();
    let result = loop {
        tokio::select! {
            _ = ctx.state.quit.notified() => break Ok(()),
            _ = requests.join_next(), if !requests.is_empty() => {}
            accepted = listener.accept(), if requests.len() < 32 => match accepted {
                Ok(stream) => {
                    let ctx = ctx.clone();
                    requests.spawn(async move { ctx.handle(stream).await; });
                }
                Err(Error::Unauthorized) => continue,
                Err(error) => break Err(error),
            },
        }
    };
    // Stop taking commands. Drain accepted work before releasing the profile.
    ctx.stop();
    drop(listener);
    while requests.join_next().await.is_some() {}
    ctx.state.tails.close();
    ctx.state.tails.wait().await;
    let joined = coordinator.await;
    let drained = ctx.supervisor().stop().await;
    ctx.db.close().await;
    joined.map_err(|_| Error::Storage)?;
    drained.map_err(|_| Error::Uncertain)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Client;
    use std::time::Duration;
    use tokio::{io::AsyncWriteExt, time::sleep};

    #[tokio::test]
    async fn malformed_frames_version_mismatch_and_lost_replies_do_not_repeat_controls() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("private");
        let p = profile.clone();
        let server = tokio::spawn(async move { run(&p).await });
        let client = timeout(HANDSHAKE, async {
            loop {
                if let Ok(client) = Client::attach(&profile).await {
                    break client;
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        let initial = client.status().await.unwrap();
        let profile = profile.canonicalize().unwrap();
        let mut malformed = transport::connect(&profile).await.unwrap();
        malformed.write_u32(u32::MAX).await.unwrap();
        drop(malformed);

        let mut req = Request {
            version: VERSION + 1,
            id: RequestId::new(),
            instance: Some(initial.instance),
            command: Command::Pause {
                revision: initial.control_revision,
                paused: true,
            },
        };
        let mut peer = transport::connect(&profile).await.unwrap();
        protocol::send(&mut peer, &req).await.unwrap();
        let response: Response = protocol::receive(&mut peer).await.unwrap();
        assert_eq!(response.result.err(), Some(Error::Version));
        assert!(!client.status().await.unwrap().paused);
        req.version = VERSION;
        let mut peer = transport::connect(&profile).await.unwrap();
        protocol::send(&mut peer, &req).await.unwrap();
        // On a Windows pipe, wait until the server has consumed the bytes.
        // Close without ever decoding its response.
        let paused = timeout(HANDSHAKE, async {
            loop {
                let current = client.status().await.unwrap();
                if current.paused {
                    break current;
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        drop(peer);
        assert_eq!(paused.control_revision, 1);

        req.command = Command::Pause {
            revision: paused.control_revision,
            paused: false,
        };
        let mut peer = transport::connect(&profile).await.unwrap();
        protocol::send(&mut peer, &req).await.unwrap();
        let response: Response = protocol::receive(&mut peer).await.unwrap();
        assert_eq!(response.result.err(), Some(Error::Uncertain));
        assert!(client.status().await.unwrap().paused);
        client.quit(&paused).await.unwrap();
        timeout(HANDSHAKE, server).await.unwrap().unwrap().unwrap();
    }
}
