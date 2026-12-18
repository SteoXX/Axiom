//! Exercise the real child process, profile lock, OS transport and journal.
use axiom_background::{Client, Error};
use std::{
    path::Path,
    process::{Child, Command},
    time::Duration,
};
use tokio::time::{sleep, timeout};

struct Host(Child);

impl Host {
    fn start(dir: &Path) -> Self {
        Self(
            Command::new(env!("CARGO_BIN_EXE_axiom-background"))
                .arg("--axiom-engine")
                .arg(dir)
                .env("AXIOM_T3_PATH", dir.join("fixture-cli"))
                .env("T3CODE_HOME", dir)
                .spawn()
                .unwrap(),
        )
    }

    async fn stopped(&mut self) {
        timeout(Duration::from_secs(10), async {
            loop {
                if let Some(status) = self.0.try_wait().unwrap() {
                    assert!(status.success());
                    break;
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("engine did not drain");
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn connect(dir: &Path) -> Client {
    timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(client) = Client::attach(dir).await
                && client.status().await.is_ok_and(|s| !s.reconciling)
            {
                break client;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("engine failed to accept connections")
}

#[tokio::test]
async fn racing_hosts_stale_clients_crash_and_explicit_quit() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("two windows è").join("p".repeat(90));
    let mut a = Host::start(&profile);
    let mut b = Host::start(&profile);
    let first = connect(&profile).await;
    let second = connect(&profile).await;
    let initial = first.status().await.unwrap();
    assert_eq!(second.status().await.unwrap().instance, initial.instance);
    let (winner, loser) = if initial.pid == a.0.id() {
        (&mut a, &mut b)
    } else {
        (&mut b, &mut a)
    };
    assert_eq!(winner.0.id(), initial.pid);
    #[cfg(target_os = "linux")]
    assert_unix_transport_only(initial.pid);
    loser.stopped().await;
    let paused = first.pause(&initial, true).await.unwrap();
    assert!(paused.paused);
    assert_eq!(second.pause(&initial, false).await, Err(Error::Stale));
    assert_eq!(second.quit(&initial).await, Err(Error::Stale));
    drop(first);
    winner.0.kill().unwrap();
    winner.0.wait().unwrap();
    let mut replacement = Host::start(&profile);
    let reopened = connect(&profile).await;
    let recovered = reopened.status().await.unwrap();
    assert_ne!(recovered.instance, initial.instance);
    assert_eq!(recovered.pid, replacement.0.id());
    assert!(recovered.paused);
    assert_eq!(second.status().await, Err(Error::Stale));
    assert_eq!(reopened.pause(&paused, false).await, Err(Error::Stale));
    let resumed = reopened.pause(&recovered, false).await.unwrap();
    assert!(!resumed.paused);
    reopened.quit(&resumed).await.unwrap();
    reopened.wait_for_shutdown().await.unwrap();
    replacement.stopped().await;
    assert!(matches!(
        Client::attach(&profile).await,
        Err(Error::Unavailable)
    ));
    let mut next = Host::start(&profile);
    let client = connect(&profile).await;
    let status = client.status().await.unwrap();
    assert!(status.paused);
    client.quit(&status).await.unwrap();
    next.stopped().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_shared_writable_profile_cannot_redirect_the_engine() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o777)).unwrap();
    assert!(matches!(
        Client::attach(dir.path()).await,
        Err(Error::Unauthorized)
    ));
}

#[cfg(target_os = "linux")]
mod active;

#[cfg(target_os = "linux")]
fn assert_unix_transport_only(pid: u32) {
    use std::{collections::BTreeSet, fs};
    let sockets: BTreeSet<_> = fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
        .filter_map(|target| {
            target
                .to_str()?
                .strip_prefix("socket:[")?
                .strip_suffix(']')
                .map(String::from)
        })
        .collect();
    let unix = fs::read_to_string(format!("/proc/{pid}/net/unix")).unwrap();
    assert!(unix.lines().skip(1).any(|line| {
        let columns: Vec<_> = line.split_whitespace().collect();
        columns.len() >= 8 && sockets.contains(columns[6]) && columns[7].starts_with("/tmp/axiom-")
    }));
    for protocol in ["tcp", "tcp6", "udp", "udp6"] {
        let table = fs::read_to_string(format!("/proc/{pid}/net/{protocol}")).unwrap();
        assert!(!table.lines().skip(1).any(|line| {
            line.split_whitespace()
                .nth(9)
                .is_some_and(|inode| sockets.contains(inode))
        }));
    }
}
