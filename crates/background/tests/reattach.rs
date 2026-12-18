//! Exercise the real transport and SQLite writer, including a client that dies
//! before it can see a launch receipt. Only the provider process is synthetic.
#![cfg(unix)]
use axiom_background::{
    Client, Error,
    workflows::{Clarify, Command, Reply},
};
use axiom_engine::{
    catalog::Change,
    clarification::{Journal, Phase, ProjectId},
    ids::RunId,
};
use axiom_infrastructure::{
    SqliteJournal,
    recovery::{Cause, Target},
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command as Process},
    time::Duration,
};

struct Owner(Child);
impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("engine è ")
        .tempdir()
        .unwrap();
    let path = dir.path();
    // tempdir may use the parent's umask. The profile belongs solely to this test.
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    let cli = path.join("fixture");
    fs::write(&cli, include_bytes!("fixtures/clarification.py")).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    for file in ["t3-0.1.16.json", "clarification-0.1.16.json"] {
        fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../providers/tests/fixtures")
                .join(file),
            path.join(file),
        )
        .unwrap();
    }
    dir
}

fn launch_engine(path: &Path) -> Owner {
    Owner(
        Process::new(env!("CARGO_BIN_EXE_axiom-background"))
            .arg("--axiom-engine")
            .arg(path)
            .env("AXIOM_T3_PATH", path.join("fixture"))
            .env("T3CODE_HOME", path.join("absent"))
            .spawn()
            .unwrap(),
    )
}

async fn ready(path: &Path) -> Client {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(client) = Client::attach(path).await
                && !client.status().await.unwrap().reconciling
            {
                break client;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap()
}

async fn create_project(client: &Client) -> ProjectId {
    let project = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    assert!(matches!(
        client
            .workflow(Command::Catalog(
                0,
                Change::Create("Test".into(), Some(project)),
            ))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
    project
}

#[tokio::test]
async fn closing_the_only_client_during_dispatch_preserves_the_original_question() {
    let dir = fixture();
    let path = dir.path();
    let mut engine = launch_engine(path);
    let sleep = || tokio::time::sleep(Duration::from_millis(30));
    let client = ready(path).await;
    let status = client.status().await.unwrap();
    let project = create_project(&client).await;
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let launch = || Command::Clarify(0, Clarify::Start(project, "Choose a date".into()));
    let command = launch();
    let window = tokio::spawn(async move { client.workflow(command).await });
    tokio::time::timeout(Duration::from_secs(12), async {
        while !path.join("starts").exists() {
            assert!(
                !window.is_finished(),
                "launch failed before the provider barrier"
            );
            sleep().await;
        }
    })
    .await
    .unwrap();
    window.abort();
    assert!(window.await.is_err());
    let before = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(before.phase, Phase::Launching);
    fs::write(path.join("release"), "").unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let run = Journal::current(&db).await.unwrap().unwrap();
            assert_eq!(run.id, before.id);
            if run.phase == Phase::Waiting {
                break;
            }
            sleep().await;
        }
    })
    .await
    .unwrap();
    let other = Client::attach(path).await.unwrap();
    let after = other.status().await.unwrap();
    assert_eq!(after.instance, status.instance);
    let response = other
        .workflow(Command::Clarify(0, Clarify::Inspect))
        .await
        .unwrap();
    let Reply::Clarification(result) = response else {
        panic!("wrong reply")
    };
    let (run, text) = result.unwrap().unwrap();
    assert_eq!(run.id, before.id);
    assert_eq!(text.as_deref(), Some("Fixture?"));
    let paused = other.pause(&after, true).await.unwrap();
    assert!(matches!(other.workflow(launch()).await, Err(Error::Paused)));
    assert_eq!(
        fs::read_to_string(path.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    other.quit(&paused).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
}

#[tokio::test]
async fn engine_crash_rechecks_the_original_receipt_before_admission() {
    let dir = fixture();
    let path = dir.path();
    let mut engine = launch_engine(path);
    let client = ready(path).await;
    let instance = client.status().await.unwrap().instance;
    let project = create_project(&client).await;
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let launch = move || Command::Clarify(0, Clarify::Start(project, "Choose a date".into()));
    let command = launch();
    let window = tokio::spawn(async move { client.workflow(command).await });
    wait_for(path.join("starts")).await;
    let original = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(original.phase, Phase::Launching);
    assert!(original.thread.is_none());
    engine.0.kill().unwrap();
    engine.0.wait().unwrap();
    assert!(window.await.unwrap().is_err());
    // Let the synthetic child exit after the loss of its output channel.
    fs::write(path.join("release"), "").unwrap();
    fs::write(path.join("hold-inspection"), "").unwrap();
    fs::write(path.join("fail-inspection"), "").unwrap();
    let mut restarted = launch_engine(path);
    wait_for(path.join("inspecting")).await;
    let client = Client::attach(path).await.unwrap();
    let boot = client.status().await.unwrap();
    assert_ne!(boot.instance, instance);
    assert!(boot.reconciling);
    assert!(matches!(
        client.workflow(launch()).await,
        Err(Error::Reconciling)
    ));
    assert_eq!(Journal::current(&db).await.unwrap(), Some(original.clone()));
    fs::remove_file(path.join("hold-inspection")).unwrap();
    let client = ready(path).await;
    let notice = db.recovery_inbox(None).await.unwrap().pop().unwrap();
    let target = Target::Clarification(RunId::try_from(original.id).unwrap());
    assert_eq!(notice.target, target);
    assert_eq!(notice.cause, Cause::ProviderUnavailable);
    assert_eq!(Journal::current(&db).await.unwrap(), Some(original.clone()));
    fs::remove_file(path.join("fail-inspection")).unwrap();
    fs::write(path.join("ambiguous-list"), "").unwrap();
    assert!(matches!(
        client.workflow(Command::Recover(target)).await,
        Ok(Reply::Recovery(Ok(())))
    ));
    let uncertain = db.recovery_inbox(None).await.unwrap();
    assert_eq!(uncertain.len(), 1);
    assert_eq!(uncertain[0].target, target);
    assert_eq!(uncertain[0].cause, Cause::OriginalSession);
    assert_eq!(Journal::current(&db).await.unwrap(), Some(original.clone()));
    fs::remove_file(path.join("ambiguous-list")).unwrap();
    assert!(matches!(
        client.workflow(Command::Recover(target)).await,
        Ok(Reply::Recovery(Ok(())))
    ));
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    let restored = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(restored.id, original.id);
    assert_eq!(restored.phase, Phase::Waiting);
    assert!(restored.thread.is_some());
    assert_eq!(
        fs::read_to_string(path.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    client.quit(&client.status().await.unwrap()).await.unwrap();
    assert!(restarted.0.wait().unwrap().success());
}

async fn wait_for(path: std::path::PathBuf) {
    tokio::time::timeout(Duration::from_secs(12), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("missing {}", path.display()));
}

#[tokio::test]
async fn a_live_engine_reports_a_lost_start_receipt_without_dispatching_again() {
    let dir = fixture();
    let path = dir.path();
    fs::write(path.join("lose-start-receipt"), "").unwrap();
    let mut engine = launch_engine(path);
    let client = ready(path).await;
    let project = create_project(&client).await;
    let launch = Command::Clarify(0, Clarify::Start(project, "Choose a date".into()));
    assert!(matches!(
        client.workflow(launch).await,
        Ok(Reply::Clarification(result)) if result.is_err()
    ));
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let original = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(original.phase, Phase::Launching);
    let target = Target::Clarification(RunId::try_from(original.id).unwrap());
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].target, target);
    assert_eq!(notices[0].cause, Cause::ProviderUnavailable);
    assert!(matches!(
        client.workflow(Command::Recover(target)).await,
        Ok(Reply::Recovery(Ok(())))
    ));
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    let waiting = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(waiting.id, original.id);
    assert_eq!(waiting.phase, Phase::Waiting);
    assert_eq!(
        fs::read_to_string(path.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    client.quit(&client.status().await.unwrap()).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
}
