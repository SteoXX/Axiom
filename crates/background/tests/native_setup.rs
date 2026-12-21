//! Real native engine with synthetic tools. No user login, AI or network.
#![cfg(any(windows, target_os = "macos"))]
mod common;
use axiom_background::{
    Client,
    setup::{Action, Diagnostics, Service, ServiceFailure as Failure, WorkerPaths},
    workflows::{Command, Reply},
};
use axiom_engine::ids::RequestId;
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
        .join(format!("t3{}", std::env::consts::EXE_SUFFIX))
        .exists()
    {
        cmd.env("AXIOM_T3_PATH", profile.join("missing-t3"))
            .env("AXIOM_CODEX_PATH", profile.join("missing-codex"));
    }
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
    assert_eq!(checks.configuration.paths, saved);
    assert_eq!(checks.worker_slots, None);
    assert!(
        apply(&client, checks.revision, Action::Start)
            .await
            .is_err()
    );
    assert!(!home.join("userdata").exists());
    quit(client, host).await;
}

#[tokio::test]
#[ignore = "requires an isolated native runner with the exact administrator policy"]
async fn native_policy_and_owned_session() {
    let temp = tempfile::Builder::new()
        .prefix("Native worker è ")
        .tempdir()
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("Axiom");
    let home = root.join("private");
    let t3 = root.join(format!("t3{}", std::env::consts::EXE_SUFFIX));
    let codex = root.join(format!("codex{}", std::env::consts::EXE_SUFFIX));
    assert!(
        Process::new("rustc")
            .args(["--edition=2024", "tests/fixtures/native_worker.rs", "-o"])
            .arg(&t3)
            .status()
            .unwrap()
            .success()
    );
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
    ] {
        fs::write(home.join(flag), "").unwrap();
        let d = inspect(&client).await;
        assert_eq!(d.service, Service::CanStart);
        assert_eq!(apply(&client, d.revision, Action::Start).await, Err(reason));
        assert!(!home.join("pid").exists());
        fs::remove_file(home.join(flag)).unwrap();
    }
    let fresh = inspect(&client).await;
    apply(&client, fresh.revision, Action::Start).await.unwrap();
    drop(client);
    let client = connect(&profile).await;
    let current = inspect(&client).await;
    assert_eq!(current.service, Service::Owned);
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
    let marker = home.join(".axiom-worker-home");
    let original = fs::read(&marker).unwrap();
    fs::write(&marker, "wrong marker").unwrap();
    assert_eq!(inspect(&client).await.worker_slots, None);
    fs::write(&marker, original).unwrap();
    assert_eq!(inspect(&client).await.worker_slots, Some(2));
    apply(&client, current.revision, Action::Stop)
        .await
        .unwrap();
    assert_eq!(inspect(&client).await.service, Service::CanStart);
    assert!(!home.join("unexpected").exists());
    quit(client, host).await;
}
