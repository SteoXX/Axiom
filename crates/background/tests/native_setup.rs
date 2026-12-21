//! Real native engine with synthetic tools. No user login, AI or network.
#![cfg(any(windows, target_os = "macos"))]
mod common;
use axiom_background::{
    Client,
    setup::{Action, Diagnostics, Service, ServiceFailure as Failure, WorkerPaths},
    workflows::{Clarify, Command, Reply},
};
use axiom_engine::{
    catalog::Change,
    clarification::{Journal, Phase, ProjectId},
    ids::RequestId,
};
use axiom_infrastructure::SqliteJournal;
use common::{Host, connect};
use std::{fs, path::Path, process::Command as Process};

async fn inspect(client: &Client) -> Diagnostics {
    let Reply::Discovery(_, d) = client.workflow(Command::Discover).await.unwrap() else {
        panic!("discovery")
    };
    d
}
async fn apply(client: &Client, revision: RequestId, action: Action) -> Result<(), Failure> {
    let Reply::Service(result) = client
        .workflow(Command::Service(revision, action))
        .await
        .unwrap()
    else {
        panic!("service")
    };
    result
}

fn start(profile: &Path) -> Host {
    let mut cmd = Process::new(env!("CARGO_BIN_EXE_axiom-background"));
    cmd.arg("--axiom-engine")
        .arg(profile)
        .env_remove("T3CODE_HOME")
        .env_remove("AXIOM_T3_PATH")
        .env_remove("AXIOM_CODEX_PATH")
        .env("AXIOM_T3_WORKER_SLOTS", "2")
        .env("CODEX_HOME", profile.parent().unwrap().join("account"))
        .env("PATH", profile.parent().unwrap())
        .env("OPENAI_API_KEY", "fixture")
        .env("CODEX_API_KEY", "fixture")
        .env("OPENAI_BASE_URL", "fixture")
        .env("NODE_OPTIONS", "fixture")
        .env("T3CODE_LAN", "true")
        .env("T3CODE_TAILSCALE_SERVE", "true");
    if !profile
        .parent()
        .unwrap()
        .join(format!("codex{}", std::env::consts::EXE_SUFFIX))
        .exists()
    {
        cmd.env("AXIOM_T3_PATH", profile.join("missing-t3"))
            .env("AXIOM_CODEX_PATH", profile.join("missing-codex"));
    }
    let user = profile.parent().unwrap().join("user");
    fs::create_dir_all(&user).unwrap();
    cmd.env("HOME", &user).env("USERPROFILE", &user);
    Host(cmd.spawn().unwrap())
}

async fn quit(client: Client, mut host: Host) {
    client.quit(&client.status().await.unwrap()).await.unwrap();
    client.wait_for_shutdown().await.unwrap();
    assert!(host.0.wait().unwrap().success());
}

#[tokio::test]
async fn save_reopen_and_reject_unverified_policy() {
    let temp = tempfile::Builder::new()
        .prefix("Worker città ")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let profile = root.join("Axiom");
    let host = start(&profile);
    let client = connect(&profile).await;
    let first = inspect(&client).await;
    assert_eq!(first.service, Service::NeedProfile);
    let home = first.configuration.paths.home.clone();
    assert!(!home.exists());
    let saved = WorkerPaths {
        home: home.clone(),
        ..Default::default()
    };
    apply(&client, first.revision, Action::Save(saved.clone()))
        .await
        .unwrap();
    assert_eq!(
        apply(&client, first.revision, Action::Start).await,
        Err(Failure::Stale)
    );
    quit(client, host).await;
    let host = start(&profile);
    let client = connect(&profile).await;
    let checks = inspect(&client).await;
    assert!(checks.configuration.saved);
    assert_eq!(checks.configuration.paths.home, saved.home);
    assert_eq!(checks.configuration.paths.t3, profile.join("missing-t3"));
    let record: WorkerPaths =
        serde_json::from_slice(&fs::read(profile.join("worker-v1.json")).unwrap()).unwrap();
    assert_eq!(record, saved);
    assert_eq!(checks.worker_slots, None);
    let status = client.status().await.unwrap();
    if status.paused {
        client.pause(&status, false).await.unwrap();
    }
    assert!(
        apply(&client, checks.revision, Action::Start)
            .await
            .is_err()
    );
    assert!(!home.join("userdata").exists());
    quit(client, host).await;
}

// This manual test uses the real T3 CLI and localhost service, but a
// synthetic, deliberately unavailable provider. It issues no AI operation.
#[tokio::test]
#[ignore = "manual T3 readiness on a disposable hosted runner only"]
async fn pinned_service_without_account() {
    assert_eq!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let codex = root.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    build_fixture(&codex);
    fs::create_dir(root.join("account")).unwrap();
    let profile = root.join("Axiom");
    let host = start(&profile);
    let client = connect(&profile).await;
    let first = inspect(&client).await;
    let paths = WorkerPaths {
        home: root.join("private"),
        t3: std::env::var_os("AXIOM_FIXTURE_T3").unwrap().into(),
        codex,
    };
    apply(&client, first.revision, Action::Save(paths))
        .await
        .unwrap();
    let status = client.status().await.unwrap();
    if status.paused {
        client.pause(&status, false).await.unwrap();
    }
    let saved = inspect(&client).await;
    assert_eq!(saved.service, Service::CanStart);
    apply(&client, saved.revision, Action::Start).await.unwrap();
    drop(client);
    let client = connect(&profile).await;
    let live = inspect(&client).await;
    assert_eq!(live.service, Service::Owned);
    assert_eq!(live.worker_slots, None);
    let flags = root.join("received-flags");
    for _ in 0..200 {
        if flags.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    apply(&client, live.revision, Action::Stop).await.unwrap();
    assert_eq!(inspect(&client).await.service, Service::CanStart);
    quit(client, host).await;
    assert!(
        flags.exists(),
        "T3 did not pass the expected flags to the fixture"
    );
}

fn build_fixture(path: &Path) {
    assert!(
        Process::new("rustc")
            .args(["--edition=2024", "tests/fixtures/native_worker.rs", "-o"])
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}

#[tokio::test]
#[ignore = "requires an isolated native runner with the exact administrator policy"]
async fn native_policy_and_owned_session() {
    let temp = tempfile::Builder::new()
        .prefix("Native worker è ")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let profile = root.join("Axiom");
    let home = root.join("private");
    let t3 = root.join(format!("t3{}", std::env::consts::EXE_SUFFIX));
    let codex = root.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    build_fixture(&t3);
    fs::copy(&t3, &codex).unwrap();
    fs::create_dir(root.join("account")).unwrap();
    let host = start(&profile);
    let client = connect(&profile).await;
    let first = inspect(&client).await;
    let saved = WorkerPaths {
        home: home.clone(),
        t3,
        codex,
    };
    apply(&client, first.revision, Action::Save(saved))
        .await
        .unwrap();
    let status = client.status().await.unwrap();
    if status.paused {
        client.pause(&status, false).await.unwrap();
    }
    for (flag, reason) in [
        ("logged-out", Failure::Login),
        ("unverified", Failure::Policy),
        ("alternate-route", Failure::Policy),
    ] {
        fs::write(home.join(flag), "").unwrap();
        let d = inspect(&client).await;
        assert_eq!(d.service, Service::CanStart);
        assert_eq!(apply(&client, d.revision, Action::Start).await, Err(reason));
        assert!(!home.join("pid").exists());
        assert!(!home.join("userdata/settings.json").exists());
        fs::remove_file(home.join(flag)).unwrap();
    }
    let fresh = inspect(&client).await;
    apply(&client, fresh.revision, Action::Start).await.unwrap();
    publish_status(&home, time::OffsetDateTime::now_utc());
    drop(client);
    let client = connect(&profile).await;
    let current = inspect(&client).await;
    assert_eq!(current.service, Service::Owned);
    assert!(matches!(
        fs::File::open(home.join("child")).unwrap().try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    assert_eq!(current.worker_slots, Some(2));
    assert_eq!(
        apply(&client, fresh.revision, Action::Stop).await,
        Err(Failure::Stale)
    );
    for flag in ["replaced", "unverified", "logged-out"] {
        fs::write(home.join(flag), "").unwrap();
        let d = inspect(&client).await;
        assert_eq!(d.worker_slots, None);
        assert_eq!(d.service, Service::Owned);
        fs::remove_file(home.join(flag)).unwrap();
    }
    let status_file = home.join("caches/codex.json");
    let provider = fs::read_to_string(&status_file).unwrap();
    fs::remove_file(&status_file).unwrap();
    assert_eq!(inspect(&client).await.worker_slots, None);
    fs::write(&status_file, provider.replace("Plus", "Business")).unwrap();
    assert_eq!(inspect(&client).await.worker_slots, None);
    for delta in [-901, 120] {
        publish_status(
            &home,
            time::OffsetDateTime::now_utc() + time::Duration::seconds(delta),
        );
        assert_eq!(inspect(&client).await.worker_slots, None);
    }
    fs::write(status_file, provider).unwrap();
    let state = home.join("userdata/server-runtime.json");
    let original = fs::read_to_string(&state).unwrap();
    fs::write(&state, original.replace("3773", "3774")).unwrap();
    assert_eq!(inspect(&client).await.worker_slots, None);
    fs::write(state, original).unwrap();
    let marker = home.join(".axiom-worker-home");
    let original = fs::read(&marker).unwrap();
    fs::write(&marker, "wrong marker").unwrap();
    assert_eq!(inspect(&client).await.worker_slots, None);
    fs::write(&marker, original).unwrap();
    assert_eq!(inspect(&client).await.worker_slots, Some(2));
    apply(&client, current.revision, Action::Stop)
        .await
        .unwrap();
    fs::File::open(home.join("child"))
        .unwrap()
        .try_lock()
        .unwrap();
    assert_eq!(inspect(&client).await.service, Service::CanStart);
    let d = inspect(&client).await;
    apply(&client, d.revision, Action::Start).await.unwrap();
    // Let the leader crash while its descendant still has the exclusive
    // child lock. A replacement must drain the old group before relaunch.
    fs::write(home.join("crash"), "").unwrap();
    let d = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let d = inspect(&client).await;
            if d.service == Service::CanStart {
                break d;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(d.worker_slots, None);
    apply(&client, d.revision, Action::Start).await.unwrap();
    // A previous provider report can never qualify a replacement.
    assert_eq!(inspect(&client).await.worker_slots, None);
    publish_status(&home, time::OffsetDateTime::now_utc());
    assert_eq!(inspect(&client).await.worker_slots, Some(2));
    let client = lost_receipt(client, &profile, &home).await;
    assert!(!home.join("unexpected").exists());
    quit(client, host).await;
    fs::File::open(home.join("child"))
        .unwrap()
        .try_lock()
        .unwrap();
}

fn publish_status(home: &Path, now: time::OffsetDateTime) {
    let checked = format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        now.date(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    );
    let report = serde_json::json!({
        "instanceId": "codex", "driver": "codex", "installed": true, "enabled": true,
        "status": "ready", "version": "0.178.0", "checkedAt": checked,
        "usageLimits": {"checkedAt":checked, "windows":[{"usedPercent":12.5}]},
        "auth": {"type":"chatgpt", "status":"authenticated", "label":"ChatGPT Plus Subscription"}
    });
    fs::write(home.join("caches/codex.json"), report.to_string()).unwrap();
}

// Lose a T3 acknowledgement after exactly one synthetic external effect.
// Reattach and inspect through the real engine even after launch authority
// has disappeared. Pending work must protect the original server from stop.
async fn lost_receipt(client: Client, profile: &Path, home: &Path) -> Client {
    let project = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    assert!(matches!(
        client
            .workflow(Command::Catalog(
                0,
                Change::Create("Fixture".into(), Some(project))
            ))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
    let launch = Command::Clarify(0, Clarify::Start(project, "Choose a date".into()));
    assert!(
        matches!(client.workflow(launch).await, Ok(Reply::Clarification(result)) if result.is_err())
    );
    drop(client);
    let db = SqliteJournal::open_read_only(profile).await.unwrap();
    let original = Journal::current(&db).await.unwrap().unwrap();
    assert_eq!(original.phase, Phase::Launching);
    fs::write(home.join("unverified"), "").unwrap();
    let client = connect(profile).await;
    let d = inspect(&client).await;
    assert_eq!(d.worker_slots, None);
    assert_eq!(
        apply(&client, d.revision, Action::Stop).await,
        Err(Failure::Pending)
    );
    let Reply::Clarification(result) = client
        .workflow(Command::Clarify(original.revision, Clarify::Inspect))
        .await
        .unwrap()
    else {
        panic!("expected a recovered clarification")
    };
    let (waiting, question) = result.unwrap().unwrap();
    assert_eq!(waiting.id, original.id);
    assert_eq!(waiting.phase, Phase::Waiting);
    assert_eq!(question.as_deref(), Some("Fixture?"));
    assert_eq!(
        fs::read_to_string(home.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    db.close().await;
    client
}
