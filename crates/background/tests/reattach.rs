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
};
use axiom_infrastructure::SqliteJournal;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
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

#[tokio::test]
async fn closing_the_only_client_during_dispatch_preserves_the_original_question() {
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
    let mut engine = Owner(
        Process::new(env!("CARGO_BIN_EXE_axiom-background"))
            .arg("--axiom-engine")
            .arg(path)
            .env("AXIOM_T3_PATH", &cli)
            .env("T3CODE_HOME", path.join("absent"))
            .spawn()
            .unwrap(),
    );
    let sleep = || tokio::time::sleep(Duration::from_millis(30));
    let client = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(client) = Client::attach(path).await
                && !client.status().await.unwrap().reconciling
            {
                break client;
            }
            sleep().await;
        }
    })
    .await
    .unwrap();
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
