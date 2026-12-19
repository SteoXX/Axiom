//! Optional, explicit Linux start. Share the exact policy and migration bytes
//! with the manual launcher, including the live PID and startup-time check.
use super::{ProbeChild, locate, spawn};
use crate::{ServiceFailure, WorkerPaths, discover};
use axiom_engine::provider::DiscoveryError;
use process_wrap::tokio::{CommandWrap, KillOnDrop, ProcessGroup};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const READY: &[u8] = b"Local T3 worker profile ready\n";

pub struct WorkerService {
    child: ProbeChild,
}

fn embedded_script() -> String {
    format!(
        "MIGRATION = b{:?}\n{}",
        include_str!("../../tests/fixtures/t3-worker-0.1.16.json"),
        include_str!("../../../../scripts/serve_workers.py"),
    )
}

impl WorkerService {
    pub async fn start(directory: &Path) -> Result<Self, ServiceFailure> {
        let path = locate().await?;
        let report = discover(&path).await?;
        if !crate::T3::can_start_service(&report) {
            return Err(DiscoveryError::Denied.into());
        }
        let script = embedded_script();
        let paths = WorkerPaths::effective()?;
        let home = paths.home.clone();
        let codex = tokio::task::spawn_blocking(move || paths.codex_path())
            .await
            .map_err(|_| ServiceFailure::Codex)?
            .map_err(|_| ServiceFailure::Codex)?;
        let path_dirs = std::env::var_os("PATH").unwrap_or_default();
        let trusted_path = std::env::join_paths(
            codex
                .parent()
                .into_iter()
                .map(Path::to_owned)
                .chain(std::env::split_paths(&path_dirs))
                .filter(|root| root.is_absolute() && !root.starts_with(directory)),
        )
        .map_err(|_| DiscoveryError::InvalidPath)?;
        if trusted_path.is_empty() {
            return Err(DiscoveryError::Missing.into());
        }
        let mut command = Command::new("/usr/bin/python3");
        command
            .args(["-I", "-c", &script])
            .current_dir(directory)
            .env("AXIOM_T3_PATH", &path)
            .env("AXIOM_CODEX_PATH", &codex)
            .env("T3CODE_HOME", home)
            .env_remove("T3CODE_LAN")
            .env_remove("T3CODE_TAILSCALE_SERVE")
            .env_remove("T3CODE_CODEX_BINARY_PATH")
            .env("PATH", trusted_path)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env("DO_NOT_TRACK", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Self::launch(command, Duration::from_secs(60)).await
    }

    async fn launch(command: Command, deadline: Duration) -> Result<Self, ServiceFailure> {
        let mut wrapper = CommandWrap::from(command);
        wrapper.wrap(KillOnDrop).wrap(ProcessGroup::leader());
        let mut service = Self {
            child: spawn(wrapper).map_err(|e| e.cause())?,
        };
        let mut stdout = service
            .child
            .0
            .stdout()
            .take()
            .ok_or(DiscoveryError::Launch)?;
        let mut message = [0; READY.len()];
        let response = timeout(deadline, stdout.read_exact(&mut message)).await;
        if matches!(response, Ok(Ok(_))) && message == READY && service.running() {
            return Ok(service);
        }
        let error = if response.is_err() {
            DiscoveryError::Timeout.into()
        } else {
            // Fixed exit codes only. No account data or subprocess output crosses IPC.
            match timeout(Duration::from_secs(1), service.child.0.inner_mut().wait()).await {
                Ok(Ok(status)) if status.code() == Some(81) => ServiceFailure::Login,
                Ok(Ok(status)) if status.code() == Some(82) => ServiceFailure::Policy,
                Ok(Ok(status)) if status.code() == Some(83) => ServiceFailure::Occupied,
                _ => DiscoveryError::Failed.into(),
            }
        };
        service.stop().await;
        Err(error)
    }

    pub fn running(&mut self) -> bool {
        // Poll the Tokio leader directly. The process-group wrapper can reap
        // via waitpid without clearing the child's PID used by our drop guard.
        !matches!(self.child.0.inner_mut().try_wait(), Ok(Some(_)))
    }

    pub async fn stop(mut self) {
        // EOF asks the launcher to terminate and reap only its own server.
        // On unresponsive startup or shutdown kill its isolated process group.
        self.child.0.stdin().take();
        if !matches!(
            timeout(Duration::from_secs(12), self.child.0.wait()).await,
            Ok(Ok(_))
        ) {
            if self.child.0.id().is_some() {
                let _ = self.child.0.start_kill();
            }
            let _ = timeout(Duration::from_secs(2), self.child.0.wait()).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(script: &str, dir: &Path) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.current_dir(dir)
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        cmd
    }

    #[tokio::test]
    async fn unrelated_files_do_not_enable_probes_that_create_t3_state() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        assert!(!super::super::initialized_home(home).await);
        std::fs::create_dir(home.join("userdata")).unwrap();
        std::fs::write(home.join("axiom-worker-policy"), "unrelated").unwrap();
        assert!(!super::super::initialized_home(home).await);
        std::fs::write(home.join("userdata/environment-id"), "fixture").unwrap();
        assert!(super::super::initialized_home(home).await);
    }

    #[test]
    fn embedded_launcher_checks_exact_migration_before_probing_tools() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("dedicated");
        let userdata = home.join("userdata");
        fs::create_dir_all(&userdata).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = root.path().join("profile");
        fs::create_dir(&profile).unwrap();
        let receipt = home.join("axiom-worker-policy");
        let valid = "axiom-single-worker-v2\n1\nNo managed policy on this machine. Every setting belongs to the user. The running server (pid 22, started now) runs without a policy, as installed.\n";
        let t3 = root.path().join("fixture");
        fs::write(&t3, "#!/bin/sh\necho probe > marker\necho 't3 v0.1.15'\n").unwrap();
        fs::set_permissions(&t3, fs::Permissions::from_mode(0o700)).unwrap();
        let check = |directory: &Path| {
            let result = std::process::Command::new("/usr/bin/python3")
                .args(["-I", "-c", &embedded_script()])
                .current_dir(directory)
                .env_clear()
                .env("PATH", root.path())
                .env("HOME", root.path())
                .env("T3CODE_HOME", &home)
                .env("AXIOM_T3_PATH", &t3)
                .output()
                .unwrap();
            assert!(!result.status.success());
            assert!(result.stdout.is_empty());
            directory.join("marker").exists()
        };
        assert!(!check(&profile)); // Nonempty, unrelated directory.
        fs::write(&receipt, "unrelated").unwrap();
        assert!(!check(&profile));
        assert_eq!(fs::read_to_string(&receipt).unwrap(), "unrelated");
        fs::write(&receipt, valid).unwrap();
        assert!(!check(root.path())); // Nested inside the Axiom data root.
        let settings = userdata.join("settings.json");
        fs::write(&settings, "{}").unwrap();
        assert!(!check(&profile));
        fs::write(
            &settings,
            include_str!("../../tests/fixtures/t3-worker-0.1.16.json"),
        )
        .unwrap();
        assert!(check(&profile));
    }

    #[tokio::test]
    async fn a_service_that_exits_clears_the_owned_process_id() {
        let temp = tempfile::tempdir().unwrap();
        let mut service = WorkerService::launch(
            fixture("echo Local T3 worker profile ready; read done", temp.path()),
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        service.child.0.stdin().take();
        timeout(Duration::from_secs(2), async {
            while service.running() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(service.child.0.id(), None);
    }

    #[tokio::test]
    async fn eof_stops_only_the_owned_service_and_a_bad_handshake_fails() {
        let root = tempfile::tempdir().unwrap();
        let launch =
            |script| WorkerService::launch(fixture(script, root.path()), Duration::from_secs(2));
        let mut child = launch("echo Local T3 worker profile ready; cat >/dev/null; touch stopped")
            .await
            .unwrap();
        assert!(child.running());
        child.stop().await;
        assert!(root.path().join("stopped").is_file());
        assert!(matches!(
            launch("echo invalid").await,
            Err(ServiceFailure::Cli(DiscoveryError::Failed))
        ));
        assert!(matches!(
            WorkerService::launch(
                fixture("cat >/dev/null", root.path()),
                Duration::from_millis(50)
            )
            .await,
            Err(ServiceFailure::Cli(DiscoveryError::Timeout))
        ));
    }
}
