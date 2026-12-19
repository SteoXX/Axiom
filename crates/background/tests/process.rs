//! Exercise the real child process, profile lock, OS transport and journal.
use axiom_background::{Client, Error};
use std::{path::Path, process::Command, time::Duration};
use tokio::time::{sleep, timeout};

mod common;
use common::{Host, connect};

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

#[tokio::test]
async fn setup_without_git_or_t3_keeps_the_engine_available() {
    use axiom_background::workflows::{Command as Workflow, Reply};
    use axiom_engine::provider::DiscoveryError;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("Città di prova");
    let mut host = Host(
        Command::new(env!("CARGO_BIN_EXE_axiom-background"))
            .arg("--axiom-engine")
            .arg(&dir)
            .env("AXIOM_T3_PATH", dir.join("absent"))
            .env("PATH", &dir)
            .env_remove("T3CODE_HOME")
            .spawn()
            .unwrap(),
    );
    let client = connect(&dir).await;
    let Reply::Discovery(Err(DiscoveryError::InvalidPath), checks) =
        client.workflow(Workflow::Discover).await.unwrap()
    else {
        panic!("unexpected local tool")
    };
    assert_eq!(checks.git, None);
    assert_eq!(checks.worker_slots, None);
    assert!(matches!(
        client
            .workflow(Workflow::Service(
                checks.revision,
                axiom_background::setup::Action::Start
            ))
            .await,
        Ok(Reply::Service(Err(_)))
    ));
    client.quit(&client.status().await.unwrap()).await.unwrap();
    host.stopped().await;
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
    assert_eq!(first.instance(), Some(initial.instance));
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
    // The replacement owns the lock already. The original owner is gone.
    timeout(Duration::from_secs(2), second.wait_for_shutdown())
        .await
        .unwrap()
        .unwrap();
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

#[tokio::test]
async fn profile_edits_are_serialized_by_the_owner_and_visible_to_read_only_clients() {
    use axiom_background::workflows::{Command, Reply};
    use axiom_engine::{
        catalog::Change,
        profiles::{self, Slot},
    };
    use axiom_infrastructure::SqliteJournal;
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profiles");
    let mut host = Host::start(&profile);
    let first = connect(&profile).await;
    let second = connect(&profile).await;
    assert!(matches!(
        first
            .workflow(Command::Catalog(0, Change::Create("Editor".into(), None)))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
    let db = SqliteJournal::open_read_only(&profile).await.unwrap();
    let project = db.catalog().await.unwrap().projects[0].id;
    let catalog = db.profiles(project).await.unwrap();
    let duplicate = || {
        Command::Profiles(
            project,
            catalog.revision,
            Box::new(profiles::Change::Duplicate(
                catalog.selected(Slot::Worker).id,
            )),
        )
    };
    let (a, b) = tokio::join!(first.workflow(duplicate()), second.workflow(duplicate()));
    let mut saved = None;
    for reply in [a, b] {
        let Reply::Profiles(reply) = reply.unwrap() else {
            panic!("unexpected reply")
        };
        match *reply {
            Ok(catalog) => assert!(saved.replace(catalog).is_none()),
            Err(error) => assert_eq!(error, profiles::Error::Stale),
        }
    }
    assert_eq!(db.profiles(project).await.unwrap(), saved.unwrap());
    assert_eq!(db.profiles(project).await.unwrap().revision, 1);
    use axiom_engine::routing::{Error as RoutingError, Mode, Policy};
    let policy = Policy {
        mode: Mode::Performance,
        ..Policy::default()
    };
    let update = || Command::Routing(project, Box::new(policy.clone()));
    let (a, b) = tokio::join!(first.workflow(update()), second.workflow(update()));
    let mut revision = None;
    for reply in [a, b] {
        let Reply::Routing(reply) = reply.unwrap() else {
            panic!("unexpected reply")
        };
        match *reply {
            Ok(saved) => assert!(revision.replace(saved).is_none()),
            Err(error) => assert_eq!(error, RoutingError::Stale),
        }
    }
    let saved = revision.unwrap();
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.mode, Mode::Performance);
    assert_eq!(db.routing(project).await.unwrap(), saved);
    first.quit(&first.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}
