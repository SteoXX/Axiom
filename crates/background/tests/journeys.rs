//! Exercise the local engine, Git copies and profile without T3 or a remote.
mod common;
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    catalog::{Change, Registration, Target},
    defects::{Error, Outcome},
};
use axiom_infrastructure::SqliteJournal;
use common::{Host, connect};
use std::{fs, path::Path, process::Command as Process};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Process::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn snapshot(path: &Path) -> Vec<String> {
    vec![
        git(path, &["status", "--porcelain", "--ignored"]),
        git(path, &["show-ref", "--head"]),
        git(path, &["worktree", "list", "--porcelain"]),
        git(path, &["diff", "--cached"]),
        git(path, &["diff"]),
        fs::read_to_string(path.join("personal.txt")).unwrap(),
    ]
}

#[tokio::test]
async fn analyze_a_dirty_project_offline_and_reopen_its_evidence() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Negozio è");
    let profile = root.path().join("profile");
    fs::create_dir(&path).unwrap();
    git(&path, &["init", "-b", "main"]);
    fs::write(
        path.join("cart.py"),
        "def total(db):\n    return db.execute('SELECT SUM(price) FROM cart').fetchone()[0]\n",
    )
    .unwrap();
    fs::write(
        path.join("journey.py"),
        include_bytes!("fixtures/journey.py"),
    )
    .unwrap();
    git(&path, &["add", "."]);
    git(
        &path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "cart",
        ],
    );
    let base = git(&path, &["rev-parse", "HEAD"]);
    fs::write(path.join("cart.py"), "staged edit").unwrap();
    git(&path, &["add", "cart.py"]);
    fs::write(path.join("cart.py"), "unsaved work").unwrap();
    fs::write(path.join("personal.txt"), "private").unwrap();
    let before = snapshot(&path);

    let gate = root.path().join("attempt");
    let start = || {
        Host(
            Process::new(env!("CARGO_BIN_EXE_axiom-background"))
                .arg("--axiom-engine")
                .arg(&profile)
                .env("AXIOM_T3_PATH", profile.join("absent"))
                .env("T3CODE_HOME", &profile)
                .env("JOURNEY_FIXTURE", &gate)
                .spawn()
                .unwrap(),
        )
    };
    let host = start();
    let client = connect(&profile).await;
    let db = SqliteJournal::open_read_only(&profile).await.unwrap();
    assert!(matches!(
        client
            .workflow(Command::Catalog(0, Change::Create("Cart".into(), None)))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
    let project = db.catalog().await.unwrap().projects[0].id;
    let python = if cfg!(windows) { "python" } else { "python3" };
    let checks =
        ["pair", "single", "change", "trio"].map(|mode| format!("{python} -B journey.py {mode}"));
    let missing = "./missing-journey".to_string();
    let slow = format!("{python} -B journey.py interrupt");
    let registration = Registration {
        profile: None,
        target: Target::Local(path.clone()),
        base: "main".into(),
        checks: [checks.to_vec(), vec![missing.clone(), slow.clone()]].concat(),
    };
    assert!(matches!(
        client
            .workflow(Command::Catalog(1, Change::Attach(project, registration)))
            .await,
        Ok(Reply::Catalog(Ok(())))
    ));
    let repo = db.catalog().await.unwrap().projects[0].repositories[0].clone();
    let analyze = |list| Command::Analyze(project, Box::new(repo.clone()), list);

    for bad in [
        vec![],
        vec![checks[0].clone(), "unregistered".into()],
        vec![checks[0].clone(); 2],
    ] {
        assert!(matches!(
            client.workflow(analyze(bad)).await,
            Ok(Reply::Analysis(Err(Error::Denied)))
        ));
    }
    let paused = client
        .pause(&client.status().await.unwrap(), true)
        .await
        .unwrap();
    assert!(matches!(
        client.workflow(analyze(checks.to_vec())).await,
        Err(axiom_background::Error::Paused)
    ));
    client.pause(&paused, false).await.unwrap();
    assert!(db.observations(project).await.unwrap().is_empty());

    let Reply::Analysis(result) = client.workflow(analyze(checks.to_vec())).await.unwrap() else {
        panic!()
    };
    result.unwrap();
    let saved = db.observations(project).await.unwrap();
    let [trio, changed, control, pair] = saved.as_slice() else {
        panic!("{saved:?}")
    };
    for row in &saved {
        assert_eq!(row.base.as_str(), base.trim());
        assert_eq!(row.repair, None);
    }
    for row in [trio, pair] {
        assert_eq!(row.outcome, Outcome::Confirmed, "{row:?}");
        assert_eq!(row.receipts.len(), 2);
        let report = row.report.as_ref().unwrap();
        assert!(report.valid());
        assert_eq!(report.observed, "125 cents");
        assert!(!report.evidence.is_empty());
    }
    assert_eq!(trio.report.as_ref().unwrap().expected, "375 cents");
    assert_eq!(pair.report.as_ref().unwrap().expected, "250 cents");
    assert!(trio.defect.is_some());
    assert_eq!(trio.defect, pair.defect);
    assert_eq!(changed.outcome, Outcome::Inconclusive);
    assert!(changed.receipts[0].changed);
    assert!(changed.defect.is_none());
    assert_eq!(control.outcome, Outcome::Passed);
    assert_eq!(control.receipts.len(), 1);
    assert!(control.defect.is_none());

    assert!(matches!(
        client.workflow(analyze(vec![missing])).await,
        Ok(Reply::Analysis(Err(Error::Unavailable)))
    ));
    let all = db.observations(project).await.unwrap();
    assert_eq!(all[0].outcome, Outcome::Inconclusive);
    assert!(all[0].receipts.is_empty());
    assert!(all[0].pending.is_none());
    assert!(!db.catalog().await.unwrap().busy(project));
    assert_eq!(fs::read_dir(profile.join("worktrees")).unwrap().count(), 0);
    assert_eq!(all[1..], saved);
    db.close().await;
    drop(host);
    let _next = start();
    let _client = connect(&profile).await;
    let reopened = SqliteJournal::open_read_only(&profile).await.unwrap();
    assert_eq!(reopened.observations(project).await.unwrap(), all);
    #[cfg(unix)]
    {
        use axiom_engine::catalog::Error as CatalogError;
        use tokio::time::{Duration, sleep, timeout};

        let other = connect(&profile).await;
        let command = analyze(vec![slow]);
        let task = tokio::spawn(async move { other.workflow(command).await });
        timeout(Duration::from_secs(8), async {
            while fs::read_to_string(&gate).as_deref().ok() != Some("12") {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("second attempt did not start");
        let row = reopened.observations(project).await.unwrap().remove(0);
        let pending = row.pending.as_ref().unwrap();
        assert_eq!(pending.attempt, 2);
        assert_eq!(pending.owner, _client.instance());
        assert_eq!(row.receipts.len(), 1);
        assert_eq!(row.outcome, Outcome::Inconclusive);
        assert!(row.defect.is_none());
        let ack = || Command::AcknowledgeCheck(project, row.operation, 2);
        assert!(matches!(
            _client.workflow(ack()).await,
            Ok(Reply::Analysis(Err(Error::Stale)))
        ));
        for change in [
            Change::Archive(project),
            Change::Remove(project),
            Change::Detach(project, repo.id),
            Change::Update(project, repo.id, repo.registration.clone()),
        ] {
            assert!(matches!(
                _client.workflow(Command::Catalog(2, change)).await,
                Ok(Reply::Catalog(Err(CatalogError::Busy)))
            ));
        }
        drop(_next);
        assert!(task.await.unwrap().is_err());
        let _replacement = start();
        let recovered = connect(&profile).await;
        assert_ne!(pending.owner, recovered.instance());
        assert_eq!(reopened.observations(project).await.unwrap()[0], row);
        assert!(reopened.catalog().await.unwrap().busy(project));
        assert!(matches!(
            recovered
                .workflow(Command::AcknowledgeCheck(project, row.operation, 1))
                .await,
            Ok(Reply::Analysis(Err(Error::Stale)))
        ));
        fs::write(gate.with_extension("stop"), "").unwrap();
        let lock = fs::File::open(&gate).unwrap();
        timeout(Duration::from_secs(3), async {
            while lock.try_lock().is_err() {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("original checker still running");
        assert!(matches!(
            recovered.workflow(ack()).await,
            Ok(Reply::Analysis(Ok(())))
        ));
        assert!(matches!(
            recovered.workflow(ack()).await,
            Ok(Reply::Analysis(Err(Error::Stale)))
        ));
        assert_eq!(fs::read_to_string(gate).unwrap(), "12");
        let released = reopened.observations(project).await.unwrap().remove(0);
        assert!(released.pending.is_none());
        assert_eq!(released.receipts, row.receipts);
        assert!(released.defect.is_none());
        assert!(pending.checkout.as_ref().unwrap().is_dir());
        assert!(pending.output.as_ref().unwrap().is_dir());
        assert!(matches!(
            recovered
                .workflow(Command::Catalog(2, Change::Remove(project)))
                .await,
            Ok(Reply::Catalog(Ok(())))
        ));
    }
    assert_eq!(snapshot(&path), before);
}
