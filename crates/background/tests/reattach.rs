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
    implementation::{Request, Stage},
};
use axiom_infrastructure::SqliteJournal;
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
    assert!(!cancelled.permits_replacement());
    fs::write(path.join("release"), "").unwrap();
    assert_eq!(launch.await.unwrap(), Err(feature::Error::Stale));
    assert_eq!(
        feature::Journal::current(&db).await.unwrap(),
        Some(cancelled)
    );
    other.quit(&paused).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
}
