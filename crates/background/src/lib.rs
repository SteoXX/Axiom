//! Same-machine composition root for the per-profile engine and its clients.
mod protocol;
mod recovery;
mod scheduler;
mod server;
pub mod setup;
mod transport;
pub mod workflows;

pub use protocol::{Error, ScheduleCommand, Status};
pub use scheduler::worker_error;
pub use server::Context;

use axiom_engine::ids::RequestId;
use protocol::{Answer, Command, Request, Response, VERSION};
use std::{
    env,
    path::{Path, PathBuf},
    process::{self, ExitCode, Stdio},
    time::Duration,
};
use tokio::time::{sleep, timeout};

const ENGINE_ARG: &str = "--axiom-engine";
const HANDSHAKE: Duration = Duration::from_secs(5);

/// Called before constructing any Dioxus runtime. The installed desktop can
/// re-exec itself on every platform, including a single-executable app bundle.
pub fn engine_entry() -> Option<ExitCode> {
    #[cfg(target_os = "macos")]
    if let Some(code) = axiom_providers::guardian_entry() {
        return Some(code);
    }
    let mut args = env::args_os().skip(1);
    if args.next()?.as_os_str() != ENGINE_ARG {
        return None;
    }
    let Some(profile) = args.next().filter(|_| args.next().is_none()) else {
        return Some(ExitCode::FAILURE);
    };
    let result = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| Error::Unavailable)
        .and_then(|runtime| runtime.block_on(server::run(Path::new(&profile))));
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    })
}

fn launch(profile: PathBuf) -> Result<(), Error> {
    let mut command = process::Command::new(env::current_exe().map_err(|_| Error::Unavailable)?);
    command
        .arg(ENGINE_ARG)
        .arg(profile)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    transport::detach(&mut command);
    let mut child = command.spawn().map_err(|_| Error::Unavailable)?;
    // Reap while this window is alive. Dropping the window never kills the
    // detached server, and the OS adopts it if its original parent exits.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[derive(Clone)]
pub struct Client {
    profile: PathBuf,
    instance: Option<RequestId>,
}

impl Client {
    pub fn instance(&self) -> Option<RequestId> {
        self.instance
    }

    /// Explicit startup only. Routine polling never respawns a quit engine.
    pub async fn start(profile: &Path) -> Result<Self, Error> {
        let path = transport::profile(profile).await?;
        match Self::handshake(path.clone()).await {
            Err(Error::Unavailable) => {}
            other => return other,
        }
        let profile = path.clone();
        tokio::task::spawn_blocking(move || launch(profile))
            .await
            .map_err(|_| Error::Unavailable)??;
        timeout(Duration::from_secs(15), async {
            loop {
                sleep(Duration::from_millis(50)).await;
                match Self::handshake(path.clone()).await {
                    Err(Error::Unavailable) => continue,
                    result => return result,
                }
            }
        })
        .await
        .unwrap_or(Err(Error::Unavailable))
    }

    pub async fn attach(profile: &Path) -> Result<Self, Error> {
        Self::handshake(transport::profile(profile).await?).await
    }

    async fn handshake(profile: PathBuf) -> Result<Self, Error> {
        let mut client = Self {
            profile,
            instance: None,
        };
        client.instance = Some(client.status().await?.instance);
        Ok(client)
    }

    async fn call(&self, command: Command) -> Result<Answer, Error> {
        let mut stream = timeout(HANDSHAKE, transport::connect(&self.profile))
            .await
            .map_err(|_| Error::Unavailable)??;
        let deadline = match command {
            Command::Workflow(_) => Duration::from_secs(3600),
            Command::Schedule(_) => Duration::from_secs(300),
            _ => HANDSHAKE,
        };
        let request = Request {
            version: VERSION,
            id: RequestId::new(),
            instance: self.instance,
            command,
        };
        timeout(HANDSHAKE, protocol::send(&mut stream, &request))
            .await
            .map_err(|_| Error::Uncertain)??;
        let reply: Response = timeout(deadline, protocol::receive(&mut stream))
            .await
            .map_err(|_| Error::Uncertain)??;
        if reply.version != VERSION {
            return Err(Error::Version);
        }
        if reply.id != request.id {
            return Err(Error::Protocol);
        }
        reply.result
    }

    pub async fn status(&self) -> Result<Status, Error> {
        match self.call(Command::Status).await? {
            Answer::Status(status) => Ok(status),
            _ => Err(Error::Protocol),
        }
    }

    pub async fn pause(&self, expected: &Status, paused: bool) -> Result<Status, Error> {
        if self.instance != Some(expected.instance) {
            return Err(Error::Stale);
        }
        match self
            .call(Command::Pause {
                revision: expected.control_revision,
                paused,
            })
            .await?
        {
            Answer::Status(status) => Ok(status),
            _ => Err(Error::Protocol),
        }
    }

    pub async fn quit(&self, expected: &Status) -> Result<(), Error> {
        if self.instance != Some(expected.instance) {
            return Err(Error::Stale);
        }
        match self
            .call(Command::Quit {
                revision: expected.control_revision,
            })
            .await?
        {
            Answer::Done => Ok(()),
            _ => Err(Error::Protocol),
        }
    }

    /// A quit reply acknowledges the durable pause. Checks may take minutes
    /// to drain. Wait for this owner only, even when a new window has already
    /// started a replacement between observations of the profile lock.
    pub async fn wait_for_shutdown(&self) -> Result<(), Error> {
        loop {
            let profile = self.profile.clone();
            let idle = tokio::task::spawn_blocking(move || {
                transport::lock(&profile).map(|owner| owner.is_some())
            })
            .await
            .map_err(|_| Error::Storage)??;
            if idle || matches!(self.status().await, Err(Error::Stale)) {
                return Ok(());
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn schedule(&self, command: ScheduleCommand) -> Result<(), Error> {
        match self.call(Command::Schedule(Box::new(command))).await? {
            Answer::Done => Ok(()),
            _ => Err(Error::Protocol),
        }
    }

    pub async fn workflow(&self, command: workflows::Command) -> Result<workflows::Reply, Error> {
        match self.call(Command::Workflow(Box::new(command))).await? {
            Answer::Workflow(reply) => Ok(*reply),
            _ => Err(Error::Protocol),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn shutdown_continues_waiting_through_a_long_accepted_check() {
        let temp = tempfile::tempdir().unwrap();
        let profile = transport::profile(&temp.path().join("private"))
            .await
            .unwrap();
        let owner = transport::lock(&profile).unwrap().unwrap();
        let client = Client {
            profile,
            instance: Some(RequestId::new()),
        };
        let wait = client.wait_for_shutdown();
        tokio::pin!(wait);
        assert!(timeout(Duration::from_secs(30), &mut wait).await.is_err());
        drop(owner);
        assert_eq!(wait.await, Ok(()));
    }
}
