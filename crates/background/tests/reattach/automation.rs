//! Exercise the public command across client detach, restart and uncertain
//! effects. The only provider is a local executable replaying synthetic data.
use super::*;
use axiom_background::workflows::NewPlan;
use axiom_engine::{
    catalog::{Registration, Target as Location},
    decisions::Autonomy,
    ids::RequestId,
    planning::{self, Model, Scope},
    settings,
};
use axiom_infrastructure::automation::State;

async fn prepare(path: &Path) -> NewPlan {
    fs::write(
        path.join("fixture"),
        include_bytes!("../fixtures/automation.py"),
    )
    .unwrap();
    fs::write(path.join("axiom-worker-policy"),
        "axiom-single-worker-v2\n1\nNo managed policy on this machine. Every setting belongs to the user. The running server (pid 1, started now) runs without a policy, as installed.\n").unwrap();
    let Implementation::Start(repo, _) = start_request(path) else {
        unreachable!()
    };
    fs::write(repo.join("unsaved"), "local edits").unwrap();
    let db = SqliteJournal::open(path).await.unwrap();
    let t3 = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let id = db
        .change_catalog(0, Change::Create("Greeting".into(), Some(t3)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let project = db
        .change_catalog(
            1,
            Change::Attach(
                id,
                Registration {
                    profile: None,
                    target: Location::Local(repo),
                    base: "main".into(),
                    checks: vec!["git grep -F hello -- greeting.txt".into()],
                },
            ),
        )
        .await
        .unwrap()
        .projects
        .remove(0);
    let mut prefs = db.settings(id).await.unwrap();
    prefs.project.autonomy = Some(Autonomy::FullAutonomous);
    let settings = db
        .save_settings(id, prefs.revision, settings::Scope::Project, prefs.project)
        .await
        .unwrap()
        .effective()
        .unwrap();
    let request = planning::review::Request {
        request: RequestId::new(),
        run: RunId::new(),
        brief: "Add a greeting".into(),
        criteria: vec!["Say hello world".into()],
        conventions: "One line of text".into(),
        repositories: vec![Scope {
            repository: project.repositories[0].id,
            read: vec!["greeting.txt".into()],
            write: vec!["greeting.txt".into()],
        }],
        impacts: Default::default(),
    };
    db.close().await;
    NewPlan {
        project,
        request,
        settings,
        model: Model::SolMedium,
    }
}

async fn start(path: &Path, plan: NewPlan) -> (Host, SqliteJournal) {
    let host = Host(
        server(path)
            .env("AXIOM_TEST_AUTOMATION", "1")
            .spawn()
            .unwrap(),
    );
    let client = connect(path).await;
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let Reply::Plan(result) = client
        .workflow(Command::Automate(Box::new(plan)))
        .await
        .unwrap()
    else {
        panic!("unexpected reply")
    };
    result.unwrap();
    drop(client);
    (host, db)
}

async fn wait(path: &Path, db: &SqliteJournal, run: RunId, expected: State) {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let state = db.automation(run).await.unwrap().unwrap();
            if !state.active() {
                assert_eq!(
                    state,
                    expected,
                    "plan {:?}, starts {:?}, schedule {:?}, diagnostics {:?}",
                    planning::Journal::generation(db, run)
                        .await
                        .unwrap()
                        .map(|g| g.state),
                    fs::read_to_string(path.join("starts")),
                    db.schedule(run, &Default::default()).await,
                    connect(path).await.status().await
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn detached_feature_runs_a_checked_fix_and_one_fresh_review() {
    let dir = profile();
    let path = dir.path();
    let plan = prepare(path).await;
    let run = plan.request.run;
    let project = plan.project.id;
    let (_host, db) = start(path, plan).await;
    wait(path, &db, run, State::Complete).await;
    assert_eq!(
        fs::read_to_string(path.join("starts")).unwrap(),
        "plan\nfeature\nreview\nfeature\nreview\n"
    );
    let review = db.review(run).await.unwrap().unwrap();
    assert!(review.clear());
    let report = db.analytics(project).await.unwrap();
    let inputs = report.runs[0].inputs.unwrap();
    assert_eq!(inputs.operator_actions, 0);
    assert_eq!(inputs.test_actions, 1);
    assert_eq!(inputs.automatic_plan_approvals, 1);
    assert_eq!(inputs.automatic_correction_batches, 1);
    assert_eq!(review.cycle, 1);
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 1);
    assert_eq!(
        fs::read_to_string(path.join("repo/unsaved")).unwrap(),
        "local edits"
    );
    assert!(!path.join("repo/greeting.txt").exists());
}

#[tokio::test]
async fn lost_review_receipt_is_inspected_once_without_restarting_automation() {
    let dir = profile();
    let path = dir.path();
    let plan = prepare(path).await;
    let run = plan.request.run;
    fs::write(path.join("lose-review"), "").unwrap();
    let (host, db) = start(path, plan).await;
    wait(path, &db, run, State::Stopped).await;
    let review = db.review(run).await.unwrap().unwrap();
    assert!(review.pending() && review.binding.is_none());
    drop(host);
    let _replacement = Host(server(path).spawn().unwrap());
    let _client = connect(path).await;
    let inspected = db.review(run).await.unwrap().unwrap();
    assert_eq!(review.job.id, inspected.job.id);
    assert!(inspected.repairable());
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Stopped));
    assert_eq!(
        fs::read_to_string(path.join("starts")).unwrap(),
        "plan\nfeature\nreview\n"
    );
}

#[tokio::test]
async fn second_window_revokes_authority_before_enqueue() {
    let dir = profile();
    let path = dir.path();
    let plan = prepare(path).await;
    let run = plan.request.run;
    let (_host, db) = start(path, plan).await;
    let other = connect(path).await;
    assert!(matches!(
        other.workflow(Command::Revoke(run)).await,
        Ok(Reply::Effect(Ok(())))
    ));
    assert!(matches!(
        other.workflow(Command::Revoke(run)).await,
        Ok(Reply::Effect(Err(feature::Error::Stale)))
    ));
    tokio::time::timeout(Duration::from_secs(10), async {
        while other.status().await.unwrap().busy {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Revoked));
    assert!(
        db.schedule(run, &Default::default())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read_to_string(path.join("starts")).unwrap(), "plan\n");
}

#[tokio::test]
async fn restart_expires_the_grant_before_original_plan_recovery() {
    let dir = profile();
    let path = dir.path();
    let plan = prepare(path).await;
    let run = plan.request.run;
    let (host, db) = start(path, plan).await;
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Planning));
    drop(host);
    let _replacement = Host(server(path).spawn().unwrap());
    let _client = connect(path).await;
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Stopped));
    let observed = planning::Journal::generation(&db, run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(observed.state, planning::State::Review);
    assert!(
        db.schedule(run, &Default::default())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read_to_string(path.join("starts")).unwrap(), "plan\n");
}

#[tokio::test]
async fn interrupted_correction_keeps_its_charge_and_requires_original_receipt() {
    use axiom_engine::scheduler::State as Queue;
    use axiom_infrastructure::inspection::Stage as ReviewStage;

    let dir = profile();
    let path = dir.path();
    let plan = prepare(path).await;
    let run = plan.request.run;
    fs::write(path.join("lose-fix"), "").unwrap();
    let (host, db) = start(path, plan).await;
    wait(path, &db, run, State::Stopped).await;
    let [thread, turn]: [String; 2] =
        serde_json::from_slice(&fs::read(path.join("fix-receipt")).unwrap()).unwrap();
    let active = db.active().await.unwrap();
    let [fix] = active.as_slice() else {
        panic!("expected exactly one held correction")
    };
    let operation = fix.lease.operation;
    assert!(fix.lease.unknown);
    let schedule = db
        .schedule(run, &Default::default())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(schedule.state, Queue::Paused);
    assert!(schedule.derived.contains_key(&fix.task.id));
    let attempt = db.worker_run(operation).await.unwrap().unwrap();
    assert_eq!(attempt.phase, feature::Phase::Launching);
    assert!(attempt.binding.is_none());
    let review = db.review(run).await.unwrap().unwrap();
    assert_eq!(review.stage, ReviewStage::Repairing);
    assert!(!review.clear());
    let charged = db.repair_budget(run).await.unwrap();
    assert_eq!(charged.cycles, 1);
    assert_eq!(charged.attempts.get(&review.findings[0].key), Some(&1));
    drop(host);

    // Reject a response for the right thread but the wrong model. Allow the
    // startup scan to finish before restoring the original observation.
    fs::write(path.join("stale-model"), "").unwrap();
    let _replacement = Host(server(path).spawn().unwrap());
    let client = connect(path).await;
    tokio::time::timeout(Duration::from_secs(15), async {
        while client.status().await.unwrap().working {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        fs::read_to_string(path.join("refused-observation")).unwrap(),
        thread
    );
    assert_eq!(db.worker_run(operation).await.unwrap().unwrap(), attempt);
    assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    let target = Target::Worker(run, operation);
    assert!(
        db.recovery_inbox(None)
            .await
            .unwrap()
            .iter()
            .any(|n| n.target == target && n.cause == Cause::OriginalSession)
    );

    fs::remove_file(path.join("stale-model")).unwrap();
    assert!(matches!(
        client.workflow(Command::Recover(target)).await,
        Ok(Reply::Recovery(Ok(())))
    ));
    let inspected = db.worker_run(operation).await.unwrap().unwrap();
    assert_eq!(inspected.id, attempt.id);
    let binding = inspected.binding.unwrap();
    assert_eq!(binding.thread.to_string(), thread);
    assert_eq!(binding.turn.0, turn);
    assert_eq!(binding.status, feature::AgentStatus::Completed);
    assert_eq!(inspected.implementation.unwrap().stage, Stage::Worker);
    assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    assert_eq!(db.review(run).await.unwrap().unwrap(), review);
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Stopped));
    assert_eq!(
        fs::read_to_string(path.join("starts")).unwrap(),
        "plan\nfeature\nreview\nfeature\n"
    );
    assert!(
        db.recovery_inbox(None)
            .await
            .unwrap()
            .iter()
            .any(|n| n.target == target && n.cause == Cause::WorkerReady)
    );
}

async fn start_grouped(path: &Path) -> (Host, SqliteJournal, RunId) {
    use axiom_engine::defects::{Impact, Probe, Promotion, Source};
    let plan = prepare(path).await;
    fs::write(path.join("grouped"), "").unwrap();
    let repo = path.join("repo");
    fs::write(
        repo.join("checks.py"),
        r#"import json, sys
from pathlib import Path
case = sys.argv[1]
target = Path("greeting.txt")
if case == "control" or target.exists() and case in target.read_text().split():
    sys.exit(0)
print("AXIOM_JOURNEY", json.dumps(dict(
    scenario="greeting." + case, title="Missing word " + case,
    description="The greeting is incomplete.", severity="High",
    impact="Word missing", steps="Read greeting.txt",
    expected="Contains " + case, observed="Missing " + case,
    environment="Synthetic greeting", evidence="Missing token " + case,
)))
sys.exit(1)
"#,
    )
    .unwrap();
    for args in [
        vec!["add", "checks.py"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "register checks",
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
    let project = plan.project.id;
    let db = SqliteJournal::open(path).await.unwrap();
    let mut repo = plan.project.repositories[0].clone();
    repo.registration.checks = ["one", "two", "three", "control"]
        .map(|s| format!("python3 -B checks.py {s}"))
        .into();
    let repository = db
        .change_catalog(2, Change::Update(project, repo.id, repo.registration))
        .await
        .unwrap()
        .projects
        .remove(0)
        .repositories
        .remove(0);
    let mut operations = Vec::new();
    for command in repository.registration.checks.iter().take(3) {
        let probe = Probe {
            project,
            repository: repository.clone(),
            command: command.clone(),
            source: Source::Journey,
        };
        operations.push(
            db.probe(path, probe, axiom_engine::journeys::classify)
                .await
                .unwrap()
                .operation,
        );
    }
    db.close().await;
    let host = Host(
        server(path)
            .env("AXIOM_TEST_AUTOMATION", "1")
            .spawn()
            .unwrap(),
    );
    let client = connect(path).await;
    let Reply::RepairReport(reply) = client
        .workflow(Command::PromoteRecovering(
            Promotion {
                project,
                operations,
                write: "greeting.txt".into(),
                automatic: true,
                impact: Impact::Routine,
            },
            Box::new(plan.settings),
        ))
        .await
        .unwrap()
    else {
        panic!("unexpected reply")
    };
    let run = reply.unwrap();
    drop(client);
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    (host, db, run)
}

#[tokio::test]
async fn detached_grouped_recovery_keeps_every_criterion_and_rechecks_after_regression() {
    let dir = profile();
    let path = dir.path();
    let (_host, db, run) = start_grouped(path).await;
    let project = db
        .schedule(run, &Default::default())
        .await
        .unwrap()
        .unwrap()
        .project;
    wait(path, &db, run, State::Complete).await;
    assert_eq!(
        fs::read_to_string(path.join("starts")).unwrap(),
        "feature\nfeature\nfeature\nreview\n"
    );
    assert!(db.review(run).await.unwrap().unwrap().clear());
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 2);
    assert_eq!(
        db.analytics(project).await.unwrap().runs[0]
            .inputs
            .unwrap()
            .automatic_correction_batches,
        2
    );
    assert!(!path.join("repo/greeting.txt").exists());
}

#[tokio::test]
async fn grouped_recovery_reconciles_a_lost_correction_without_resubmitting() {
    let dir = profile();
    let path = dir.path();
    fs::write(path.join("lose-fix"), "").unwrap();
    let (host, db, run) = start_grouped(path).await;
    wait(path, &db, run, State::Stopped).await;
    let [thread, turn]: [String; 2] =
        serde_json::from_slice(&fs::read(path.join("fix-receipt")).unwrap()).unwrap();
    let active = db.active().await.unwrap();
    let [fix] = active.as_slice() else {
        panic!("expected one held correction")
    };
    let op = fix.lease.operation;
    assert!(fix.lease.unknown);
    let charged = db.repair_budget(run).await.unwrap();
    assert_eq!(charged.cycles, 1);
    drop(host);
    let _replacement = Host(server(path).spawn().unwrap());
    let _client = connect(path).await;
    let receipt = db.worker_run(op).await.unwrap().unwrap().binding.unwrap();
    assert_eq!(receipt.thread.to_string(), thread);
    assert_eq!(receipt.turn.0, turn);
    assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    assert_eq!(db.automation(run).await.unwrap(), Some(State::Stopped));
    assert!(db.review(run).await.unwrap().is_none());
    assert_eq!(
        fs::read_to_string(path.join("starts")).unwrap(),
        "feature\nfeature\n"
    );
}
