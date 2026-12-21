//! The engine holds the only writer to a guardian's stdin. Dropping the
//! handle, cancelling startup and losing the engine all close that pipe.
//! The guardian owns the real T3 child until its entire group is signalled.
use crate::ServiceFailure;
use axiom_engine::provider::DiscoveryError;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, setsid, waitid},
};
use std::{
    io::{self, Read, Write},
    os::{fd::AsFd, unix::process::CommandExt},
    path::Path,
    process::{ExitCode, Stdio},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time::timeout,
};

const MODE: &str = "--axiom-t3-guardian";
const START: u8 = 1;
const RESPONSE: &[u8] = b"AXIOM-T3\0";
const TICK: Duration = Duration::from_millis(50);

pub(super) struct Owned {
    guardian: Child,
    pid: u32,
}

impl Owned {
    pub(super) fn command(t3: &Path) -> Command {
        // An unavailable executable gives spawn an empty path and fails closed.
        let mut command = Command::new(std::env::current_exe().unwrap_or_default());
        command.arg(MODE).arg(t3);
        command
    }

    pub(super) async fn spawn(mut command: Command) -> Result<Self, ServiceFailure> {
        // Never kill the guardian on drop. It must outlive the pipe to clean up.
        let mut guardian = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(false)
            .spawn()
            .map_err(|_| DiscoveryError::Launch)?;
        let input = guardian.stdin.as_mut().ok_or(DiscoveryError::Launch)?;
        let mut output = guardian.stdout.take().ok_or(DiscoveryError::Launch)?;
        let mut header = [0; RESPONSE.len()];
        let pid = timeout(Duration::from_secs(10), async {
            input.write_u8(START).await?;
            output.read_exact(&mut header).await?;
            output.read_u32().await
        })
        .await
        .map_err(|_| DiscoveryError::Timeout)?
        .map_err(|_| DiscoveryError::Launch)?;
        if header != RESPONSE || !(2..=i32::MAX as u32).contains(&pid) || Some(pid) == guardian.id()
        {
            return Err(DiscoveryError::InvalidOutput.into());
        }
        Ok(Self { guardian, pid })
    }

    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    pub(super) fn running(&mut self) -> bool {
        matches!(self.guardian.try_wait(), Ok(None))
    }

    pub(super) async fn stop(mut self) -> Result<(), ServiceFailure> {
        self.guardian.stdin.take();
        // The guardian bounds TERM itself, then kills and reaps the group
        // leader. An IPC timeout must not release the home lock early.
        if self.guardian.wait().await.is_ok_and(|s| s.success()) {
            Ok(())
        } else {
            Err(DiscoveryError::Failed.into())
        }
    }
}

/// Called by the engine before runtime initialization. No user-supplied
/// service arguments, PID, shell command or status file can direct cleanup.
pub fn guardian_entry() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.as_os_str() != MODE {
        return None;
    }
    let Some(t3) = args.next() else {
        return Some(ExitCode::FAILURE);
    };
    let t3 = Path::new(&t3);
    if args.next().is_some() || !t3.is_absolute() || setsid().is_err() {
        return Some(ExitCode::FAILURE);
    }
    Some(if supervise(t3, io::stdin(), io::stdout()).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

// WNOWAIT keeps the group leader's PID reserved even if T3 exits before
// its descendants. No group signal is issued after the child is reaped.
fn alive(pid: Pid) -> rustix::io::Result<bool> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    rustix::io::retry_on_intr(|| waitid(WaitId::Pid(pid), options)).map(|status| status.is_none())
}

fn supervise(t3: &Path, mut input: impl Read + AsFd, mut output: impl Write) -> io::Result<()> {
    let mut request = [0];
    input.read_exact(&mut request)?;
    if request != [START] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut service = std::process::Command::new(t3)
        .args(["serve", "--host", "127.0.0.1"])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let pid = Pid::from_child(&service);
    let response = output
        .write_all(RESPONSE)
        .and_then(|_| output.write_all(&service.id().to_be_bytes()))
        .and_then(|_| output.flush());
    let mut pipe = [PollFd::new(&input, PollFlags::IN)];
    let tick = Timespec::try_from(TICK).unwrap();
    while response.is_ok() && alive(pid) == Ok(true) {
        // No more input is expected. EOF, data and errors all mean stop.
        match poll(&mut pipe, Some(&tick)) {
            Ok(0) | Err(Errno::INTR) => {}
            _ => break,
        }
    }

    if alive(pid) == Ok(true) {
        let _ = kill_process_group(pid, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && alive(pid) == Ok(true) {
            std::thread::sleep(TICK);
        }
    }
    if alive(pid) != Err(Errno::CHILD) {
        let _ = kill_process_group(pid, Signal::KILL);
    }
    service.wait()?;
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    // Re-enter this test binary in lieu of the desktop's engine_entry. The
    // normal harness output goes to /dev/null, leaving stderr for our PID.
    #[tokio::test]
    async fn guardian_fixture() {
        match std::env::var("AXIOM_GUARDIAN_FIXTURE").as_deref() {
            Ok("engine") => {
                // Forward the PID, then hold the only writer until killed.
                let owned = Owned::spawn(fixture(Path::new("."))).await.unwrap();
                io::stderr().write_all(RESPONSE).unwrap();
                io::stderr().write_all(&owned.pid().to_be_bytes()).unwrap();
                let _ = io::stdin().read_exact(&mut [0; 2]);
            }
            Ok("guardian") => {
                setsid().unwrap();
                let _ = supervise(Path::new("./t3"), io::stdin(), io::stderr());
            }
            _ => {}
        }
    }

    fn fixture(dir: &Path) -> Command {
        let test = module_path!().split_once("::").unwrap().1;
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                r#"exec "$1" --exact "$2" --nocapture 2>&1 >/dev/null"#,
                "fixture",
            ])
            .arg(std::env::current_exe().unwrap())
            .arg(format!("{test}::guardian_fixture"))
            .current_dir(dir)
            .env_clear()
            .env("AXIOM_GUARDIAN_FIXTURE", "guardian")
            .env("PATH", "/usr/bin:/bin");
        command
    }

    #[tokio::test]
    async fn an_abnormal_guardian_exit_cannot_confirm_stop() {
        let guardian = Command::new("/usr/bin/false").spawn().unwrap();
        assert!(Owned { guardian, pid: 2 }.stop().await.is_err());
    }

    #[tokio::test]
    async fn handshake_requires_a_launched_service() {
        assert!(guardian_entry().is_none());
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("missing t3");
        let command = Owned::command(&path);
        let args: Vec<_> = command.as_std().get_args().collect();
        assert_eq!(args, [std::ffi::OsStr::new(MODE), path.as_os_str()]);
        assert!(Owned::spawn(fixture(root.path())).await.is_err());
    }

    #[tokio::test]
    async fn stop_eof_and_service_exit_clean_only_the_owned_group() {
        let mut unrelated = Command::new("/bin/sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        for action in ["stop", "drop", "engine-killed", "exit"] {
            let root = tempfile::Builder::new()
                .prefix("T3 città ")
                .tempdir()
                .unwrap();
            let dir = root.path();
            let t3 = dir.join("t3");
            fs::write(
                &t3,
                r#"#!/bin/sh
[ "$*" = "serve --host 127.0.0.1" ] || exit 1
exec 3>held
(trap '' TERM; exec sleep 15) &
echo "$$" >pid
while [ ! -e exit ]; do sleep 0.02; done
"#,
            )
            .unwrap();
            fs::set_permissions(&t3, fs::Permissions::from_mode(0o700)).unwrap();
            let fifo = dir.join("held");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            // The descendant inherits the only remaining writer. EOF proves
            // it stopped, including when the leader exited independently.
            let keeper = fs::File::options()
                .read(true)
                .write(true)
                .open(&fifo)
                .unwrap();
            let mut reader = fs::File::open(&fifo).unwrap();
            let mut command = fixture(dir);
            if action == "engine-killed" {
                command.env("AXIOM_GUARDIAN_FIXTURE", "engine");
            }
            let mut service = Owned::spawn(command).await.unwrap();
            timeout(Duration::from_secs(3), async {
                while fs::read_to_string(dir.join("pid"))
                    .unwrap_or_default()
                    .trim()
                    != service.pid().to_string()
                {
                    tokio::time::sleep(TICK).await;
                }
            })
            .await
            .unwrap();
            assert!(service.running());
            drop(keeper);
            // Read EOF itself. A poll on a macOS FIFO can time out even
            // after its last writer closes. First demonstrate that a writer
            // still exists before triggering each shutdown condition.
            let mut eof = tokio::task::spawn_blocking(move || reader.read(&mut [0]));
            assert!(timeout(TICK, &mut eof).await.is_err(), "{action}");
            match action {
                "stop" => service.stop().await.unwrap(),
                "drop" => drop(service),
                "engine-killed" => service.guardian.kill().await.unwrap(),
                _ => {
                    fs::write(dir.join("exit"), "").unwrap();
                    timeout(Duration::from_secs(3), async {
                        while service.running() {
                            tokio::time::sleep(TICK).await;
                        }
                    })
                    .await
                    .unwrap();
                }
            }
            let read = timeout(Duration::from_secs(4), eof)
                .await
                .unwrap_or_else(|_| panic!("writer survived {action}"));
            assert_eq!(read.unwrap().unwrap(), 0, "{action}");
            assert!(unrelated.try_wait().unwrap().is_none());
        }
        unrelated.kill().await.unwrap();
    }
}
