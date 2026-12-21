use super::super::{ProbeChild, owned_command, spawn};
use crate::ServiceFailure;
use axiom_engine::provider::DiscoveryError;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::sleep};

// The official installer writes this two-line shim. Launch its binary
// directly so the reported server PID must be the job's original process.
pub(crate) fn executable(path: PathBuf) -> Result<PathBuf, DiscoveryError> {
    let invalid = DiscoveryError::InvalidPath;
    let exe = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cmd"))
    {
        if !path.metadata().is_ok_and(|m| m.is_file() && m.len() < 8192) {
            return Err(invalid);
        }
        let text = std::fs::read_to_string(path).map_err(|_| invalid)?;
        let target = text
            .strip_prefix("@echo off\r\n\"")
            .and_then(|s| s.strip_suffix("\" %*"))
            .filter(|p| !p.contains(['"', '\r', '\n', '%']))
            .ok_or(invalid)?;
        PathBuf::from(target)
    } else {
        path
    };
    if !exe.is_absolute()
        || !exe
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        || !exe.is_file()
    {
        return Err(invalid);
    }
    Ok(exe)
}

pub(super) struct Owned {
    child: ProbeChild,
    pid: u32,
}

impl Owned {
    pub(super) fn command(t3: &Path) -> Command {
        let mut cmd = Command::new(t3);
        cmd.args(["serve", "--host", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    }

    pub(super) async fn spawn(command: Command) -> Result<Self, ServiceFailure> {
        // process-wrap creates suspended, assigns a kill-on-close job and
        // only then resumes. Assignment failure is never retried uncontained.
        let child = spawn(owned_command(command)).map_err(|e| e.cause())?;
        let pid = child.0.id().ok_or(DiscoveryError::Launch)?;
        Ok(Self { child, pid })
    }

    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    pub(super) fn running(&mut self) -> bool {
        match self.child.0.inner_mut().try_wait() {
            Ok(None) => true,
            Ok(Some(_)) => {
                // A confirmed dead leader cannot authorize more work.
                // Keep the job for draining on stop or replacement.
                let _ = self.child.0.start_kill();
                false
            }
            // An observation error denies work without killing a live job.
            Err(_) => false,
        }
    }

    pub(super) async fn stop(mut self) -> Result<(), ServiceFailure> {
        // A request deadline cannot release the home lock. process-wrap's
        // job wait observes the leader and the active process count. Keep
        // draining after a transient wait failure, even if the UI detached.
        let _ = self.child.0.start_kill();
        while self.child.0.wait().await.is_err() {
            if matches!(self.child.0.try_wait(), Ok(Some(_))) {
                break;
            }
            sleep(Duration::from_millis(250)).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_official_cmd_shim_identifies_a_native_server() {
        let root = tempfile::tempdir().unwrap();
        let cmd = root.path().join("t3.cmd");
        let binary = root.path().join("Città t3.exe");
        std::fs::write(&binary, "").unwrap();
        let shim = format!("@echo off\r\n\"{}\" %*", binary.display());
        std::fs::write(&cmd, &shim).unwrap();
        assert_eq!(executable(cmd.clone()).unwrap(), binary);
        std::fs::write(&cmd, format!("{shim}\r\nexit")).unwrap();
        assert!(executable(cmd).is_err());
    }
}
