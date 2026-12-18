//! Exercise the real transport and SQLite writer, including a client that dies
//! before it can see a launch receipt. Only the provider process is synthetic.
#![cfg(unix)]
use axiom_background::{
    Client, Error,
    workflows::{Clarify, Command, Implementation, Reply},
};
use axiom_engine::{
    catalog::Change,
    clarification::{Journal, Phase, ProjectId},
    feature,
    ids::RunId,
    implementation::{Request, Stage},
};
use axiom_infrastructure::{
    SqliteJournal,
    recovery::{Cause, Target},
};
use std::{
    fs, os::unix::fs::PermissionsExt, path::Path, process::Command as Process, time::Duration,
};

mod common;
use common::{Host, connect};

fn profile() -> tempfile::TempDir {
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

fn server(path: &Path) -> Process {
    let mut command = Process::new(env!("CARGO_BIN_EXE_axiom-background"));
    command
        .arg("--axiom-engine")
        .arg(path)
        .env("AXIOM_T3_PATH", path.join("fixture"))
        .env("T3CODE_HOME", path);
    command
}

#[tokio::test]
async fn closing_the_only_client_during_dispatch_preserves_the_original_question() {
    let dir = profile();
    let path = dir.path();
    let mut engine = Host(
        server(path)
            .env("T3CODE_HOME", path.join("absent"))
            .spawn()
            .unwrap(),
    );
    let sleep = || tokio::time::sleep(Duration::from_millis(30));
    let client = connect(path).await;
    let status = client.status().await.unwrap();
    let project = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    assert!(matches!(
        client
            .workflow(Command::Catalog(
                0,
                Change::Create("Test".into(), Some(project))
            ))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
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

async fn implement(
    client: &Client,
    revision: i64,
    action: Implementation,
) -> Result<Option<feature::Run>, feature::Error> {
    let Reply::Implementation(result) = client
        .workflow(Command::Implement(revision, action))
        .await
        .unwrap()
    else {
        panic!("wrong reply");
    };
    *result
}

fn start_request(path: &Path) -> Implementation {
    fs::create_dir(path.join("userdata")).unwrap();
    let repo = path.join("repo");
    fs::create_dir(&repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
            "--allow-empty",
        ],
    ] {
        assert!(
            Process::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    Implementation::Start(
        repo,
        Request {
            brief: "Make a change".into(),
            criteria: "One file".into(),
            command: "git status --short --branch".into(),
        },
    )
}

#[tokio::test]
async fn second_window_cannot_steal_preparation_or_commit_receipts() {
    let dir = profile();
    let path = dir.path();
    let start = start_request(path);
    fs::write(path.join("release"), "").unwrap();
    let git = path.join("git");
    fs::write(&git, include_bytes!("fixtures/git-barrier.sh")).unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o700)).unwrap();
    let original = std::env::var_os("PATH").unwrap();
    let mut engine = Host(
        server(path)
            .env("AXIOM_FIXTURE_PATH", &original)
            .env(
                "PATH",
                std::env::join_paths(
                    std::iter::once(path.to_owned()).chain(std::env::split_paths(&original)),
                )
                .unwrap(),
            )
            .spawn()
            .unwrap(),
    );
    let first = connect(path).await;
    let other = connect(path).await;
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let launch = tokio::spawn(async move { implement(&first, 0, start).await });
    let pause = || tokio::time::sleep(Duration::from_millis(25));
    let inspect = async |gate: &str, phase, stage| {
        tokio::time::timeout(Duration::from_secs(12), async {
            while !path.join(format!("held-{gate}")).exists() {
                pause().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("missing Git barrier {gate}"));
        let run = feature::Journal::current(&db).await.unwrap().unwrap();
        assert_eq!(run.phase, phase);
        assert_eq!(run.implementation.as_ref().unwrap().stage, stage);
        assert_eq!(
            implement(&other, run.revision, Implementation::Inspect).await,
            Ok(Some(run.clone()))
        );
        assert_eq!(
            implement(&other, run.revision, Implementation::Verify).await,
            Err(feature::Error::Busy)
        );
        if matches!(stage, Stage::Committing | Stage::Testing) {
            assert_eq!(
                implement(&other, run.revision, Implementation::Cancel).await,
                Err(feature::Error::Busy)
            );
            assert_eq!(feature::Journal::current(&db).await.unwrap(), Some(run));
        }
        fs::write(path.join(format!("release-{gate}")), "").unwrap();
    };
    inspect("preparing", feature::Phase::Preparing, Stage::Worker).await;
    let run = launch.await.unwrap().unwrap().unwrap();
    assert_eq!(run.phase, feature::Phase::Bound);
    inspect("committing", feature::Phase::Bound, Stage::Committing).await;
    inspect("testing", feature::Phase::Bound, Stage::Testing).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while other.status().await.unwrap().busy {
            pause().await;
        }
    })
    .await
    .unwrap();
    let done = feature::Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(done.id, run.id);
    assert_eq!(done.implementation.unwrap().stage, Stage::Passed);
    assert_eq!(
        fs::read_to_string(path.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    other.quit(&other.status().await.unwrap()).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
}

#[tokio::test]
async fn pause_and_cancel_reach_the_owner_while_a_launch_is_unresolved() {
    let dir = profile();
    let path = dir.path();
    let start = start_request(path);
    let mut engine = Host(server(path).spawn().unwrap());
    let first = connect(path).await;
    let other = connect(path).await;
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let launch = tokio::spawn(async move { implement(&first, 0, start).await });
    tokio::time::timeout(Duration::from_secs(10), async {
        while !path.join("starts").exists() {
            assert!(!launch.is_finished());
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let run = feature::Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(run.phase, feature::Phase::Launching);
    let paused = other
        .pause(&other.status().await.unwrap(), true)
        .await
        .unwrap();
    let cancelled = implement(&other, run.revision, Implementation::Cancel)
        .await
        .unwrap()
        .unwrap();
    assert!(cancelled.cancelled);
    assert_eq!(cancelled.id, run.id);
    assert_eq!(cancelled.phase, run.phase);
    assert!(cancelled.binding.is_none());
    assert!(!cancelled.permits_replacement());
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].target,
        Target::Implementation(run.id.try_into().unwrap())
    );
    assert_eq!(notices[0].cause, Cause::CancelRequested);
    assert!(notices[0].cancel_requested);
    fs::write(path.join("release"), "").unwrap();
    assert_eq!(launch.await.unwrap(), Err(feature::Error::Stale));
    assert_eq!(
        feature::Journal::current(&db).await.unwrap(),
        Some(cancelled)
    );
    other.quit(&paused).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
}

fn launch_engine(path: &Path) -> Host {
    Host(
        server(path)
            .env("T3CODE_HOME", path.join("absent"))
            .spawn()
            .unwrap(),
    )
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
async fn engine_crash_rechecks_the_original_receipt_before_admission() {
    let dir = profile();
    let path = dir.path();
    let mut engine = launch_engine(path);
    let client = connect(path).await;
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
    let client = connect(path).await;
    let notice = db.recovery_inbox(None).await.unwrap().pop().unwrap();
    let target = Target::Clarification(
        original.id.try_into().unwrap(),
        original.id.try_into().unwrap(),
    );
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
    let dir = profile();
    let path = dir.path();
    fs::write(path.join("lose-start-receipt"), "").unwrap();
    let mut engine = launch_engine(path);
    let client = connect(path).await;
    let project = create_project(&client).await;
    let launch = Command::Clarify(0, Clarify::Start(project, "Choose a date".into()));
    assert!(matches!(
        client.workflow(launch).await,
        Ok(Reply::Clarification(result)) if result.is_err()
    ));
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let original = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(original.phase, Phase::Launching);
    let run_id = RunId::try_from(original.id).unwrap();
    let target = Target::Clarification(run_id, original.id.try_into().unwrap());
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].target, target);
    assert_eq!(notices[0].cause, Cause::ProviderUnavailable);

    fs::write(path.join("timeout-discovery"), "").unwrap();
    let timed_out = tokio::time::timeout(
        Duration::from_secs(25),
        client.workflow(Command::Clarify(original.revision, Clarify::Inspect)),
    )
    .await
    .unwrap();
    assert!(matches!(timed_out,
        Ok(Reply::Clarification(result)) if *result == Err(axiom_engine::clarification::Error::Timeout)
    ));
    assert_eq!(Journal::current(&db).await.unwrap(), Some(original.clone()));
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].target, target);
    assert_eq!(notices[0].cause, Cause::Timeout);
    fs::remove_file(path.join("timeout-discovery")).unwrap();

    let Reply::Clarification(result) = client
        .workflow(Command::Clarify(original.revision, Clarify::Inspect))
        .await
        .unwrap()
    else {
        panic!("wrong reply");
    };
    let (waiting, question) = result.unwrap().unwrap();
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    assert_eq!(waiting.id, original.id);
    assert_eq!(waiting.phase, Phase::Waiting);
    assert!(matches!(
        client.workflow(Command::Clarify(
            waiting.revision,
            Clarify::Answer(question.unwrap(), "Thursday".into()),
        )).await,
        Ok(Reply::Clarification(result)) if result.is_err()
    ));
    let answer = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(answer.phase, Phase::Sending);
    let answer_target =
        Target::Clarification(run_id, answer.answer_key.unwrap().try_into().unwrap());
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].target, answer_target);
    assert!(matches!(
        client.workflow(Command::Recover(target)).await,
        Ok(Reply::Recovery(Err(axiom_engine::scheduler::Error::Stale)))
    ));
    assert_eq!(Journal::current(&db).await.unwrap(), Some(answer));
    assert!(!path.join("answer-inspected").exists());
    assert_eq!(db.recovery_inbox(None).await.unwrap(), notices);
    assert!(matches!(
        client.workflow(Command::Recover(answer_target)).await,
        Ok(Reply::Recovery(Ok(())))
    ));
    assert!(path.join("answer-inspected").exists());
    assert_eq!(
        Journal::current(&db).await.unwrap().unwrap().phase,
        Phase::Completed
    );
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(path.join("sends"))
            .unwrap()
            .lines()
            .count(),
        1
    );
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
