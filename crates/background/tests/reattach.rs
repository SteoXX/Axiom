//! Exercise the real transport and SQLite writer, including a client that dies
//! before it can see a launch receipt. Only the provider process is synthetic.
#![cfg(unix)]
use axiom_background::{
    Client, Error,
    workflows::{Clarify, Command, Implementation, Reply, Revision},
};
use axiom_engine::{
    catalog::Change,
    clarification::{self, Journal, Phase, ProjectId, ThreadId, TurnId},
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
    // A responding T3 service has an initialized environment even without
    // any worker policy or settings. Keep the two simulated homes separate.
    for home in [path.to_path_buf(), path.join("ordinary")] {
        fs::create_dir_all(home.join("userdata")).unwrap();
        fs::write(home.join("userdata/environment-id"), "fixture").unwrap();
    }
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
        .env("AXIOM_SIMULATED_T3", "1")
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
            .env("T3CODE_HOME", path.join("ordinary"))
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
            repair_defects: vec![],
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
    #[cfg(target_os = "linux")]
    {
        use axiom_background::setup::{Action, ServiceFailure};
        let Reply::Discovery(_, checks) = other.workflow(Command::Discover).await.unwrap() else {
            panic!("missing discovery")
        };
        // There is no owned service, but a passed candidate awaiting Git
        // revalidation must never be treated as an unresolved provider turn.
        assert!(matches!(
            other
                .workflow(Command::Service(checks.revision, Action::Stop))
                .await,
            Ok(Reply::Service(Err(ServiceFailure::Stale)))
        ));
    }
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

#[tokio::test]
async fn late_running_receipt_cannot_erase_a_newer_cancellation() {
    let dir = profile();
    let path = dir.path();
    let start = start_request(path);
    fs::write(path.join("release"), "").unwrap();
    fs::write(path.join("running-inspection"), "").unwrap();
    let mut first = Host(server(path).spawn().unwrap());
    let client = connect(path).await;
    let original = implement(&client, 0, start).await.unwrap().unwrap();
    assert_eq!(
        original.binding.as_ref().unwrap().status,
        feature::AgentStatus::Running
    );
    first.0.kill().unwrap();
    first.0.wait().unwrap();

    // Hold the original Running receipt while a second window cancels it.
    fs::write(path.join("hold-inspection"), "").unwrap();
    let mut second = Host(server(path).spawn().unwrap());
    wait_for(path.join("inspecting")).await;
    let other = Client::attach(path).await.unwrap();
    assert!(other.status().await.unwrap().reconciling);
    let cancelled = implement(&other, original.revision, Implementation::Cancel)
        .await
        .unwrap()
        .unwrap();
    assert!(cancelled.cancelled);
    let db = SqliteJournal::open_read_only(path).await.unwrap();
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].cause, Cause::CancelRequested);
    fs::remove_file(path.join("hold-inspection")).unwrap();
    let ready = connect(path).await;
    assert_eq!(db.recovery_inbox(None).await.unwrap(), notices);
    assert_eq!(
        feature::Journal::current(&db).await.unwrap(),
        Some(cancelled.clone())
    );

    // Only the original terminal observation can retire this guidance.
    fs::remove_file(path.join("running-inspection")).unwrap();
    let done = implement(&ready, cancelled.revision, Implementation::Inspect)
        .await
        .unwrap()
        .unwrap();
    assert!(done.cancelled);
    assert_eq!(
        done.binding.unwrap().status,
        feature::AgentStatus::Completed
    );
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(path.join("starts"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    ready.quit(&ready.status().await.unwrap()).await.unwrap();
    assert!(second.0.wait().unwrap().success());
}

fn launch_engine(path: &Path) -> Host {
    Host(
        server(path)
            .env("T3CODE_HOME", path.join("ordinary"))
            .spawn()
            .unwrap(),
    )
}

fn confidence(path: &Path, run: RunId) -> Option<bool> {
    let output = Process::new(path.join("fixture"))
        .args(["fixture-confidence", &run.to_string()])
        .output()
        .unwrap();
    assert!(output.status.success());
    match String::from_utf8(output.stdout).unwrap().trim() {
        "0" => Some(false),
        "1" => Some(true),
        "unknown" => None,
        other => panic!("unexpected observation: {other}"),
    }
}

#[tokio::test]
async fn discovery_failure_invalidates_only_confirmed_original_turns() {
    use axiom_engine::{planning, planning::Generation};

    let dir = profile();
    let path = dir.path();
    let mut engine = launch_engine(path);
    let client = connect(path).await;
    let project = create_project(&client).await;
    let db = SqliteJournal::open(path).await.unwrap();
    let observed: serde_json::Value =
        serde_json::from_slice(&fs::read(path.join("clarification-0.1.16.json")).unwrap()).unwrap();
    let thread: ThreadId = serde_json::from_value(observed["thread"]["threadId"].clone()).unwrap();
    let turn: TurnId = serde_json::from_value(observed["thread"]["latestRunId"].clone()).unwrap();
    let id = RunId::new();
    let run = clarification::Run {
        id: id.to_string().parse().unwrap(),
        profile: clarification::Profile::LocalCodex,
        revision: 1,
        project,
        thread: Some(thread),
        first: Some(turn.clone()),
        first_measurement: None,
        second_measurement: None,
        answer_key: None,
        second: None,
        phase: Phase::Asking,
    };
    db.append(&run).await.unwrap();
    fs::write(path.join("starts"), format!("Axiom {id}\n")).unwrap();
    fs::write(path.join("deny-discovery"), "").unwrap();
    let inspect = || Command::Clarify(run.revision, Clarify::Inspect);
    assert!(matches!(
        client.workflow(inspect()).await,
        Ok(Reply::Clarification(result)) if *result == Err(clarification::Error::Denied)
    ));
    assert_eq!(confidence(path, id), Some(false));
    assert_eq!(Journal::current(&db).await.unwrap(), Some(run.clone()));
    assert!(
        db.catalog()
            .await
            .unwrap()
            .active
            .iter()
            .any(|entry| entry.run == id)
    );

    fs::remove_file(path.join("deny-discovery")).unwrap();
    fs::write(path.join("hold-inspection"), "").unwrap();
    fs::write(path.join("running-inspection"), "").unwrap();
    let command = inspect();
    let inspector = client.clone();
    let observation = tokio::spawn(async move { inspector.workflow(command).await });
    wait_for(path.join("inspecting")).await;
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(2), client.workflow(inspect())).await.unwrap(),
        Ok(Reply::Clarification(result)) if *result == Err(clarification::Error::Stale)
    ));
    fs::remove_file(path.join("hold-inspection")).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while confidence(path, id) != Some(true) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(Journal::current(&db).await.unwrap(), Some(run));
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    fs::remove_file(path.join("running-inspection")).unwrap();
    assert!(matches!(
        observation.await.unwrap(),
        Ok(Reply::Clarification(result)) if result.as_ref().as_ref().is_ok_and(
            |state| state.as_ref().is_some_and(|(run, _)| run.phase == Phase::Waiting)
        )
    ));

    let plan = Generation {
        id: planning::PlanId::new(),
        revision: planning::Revision::FIRST,
        sequence: 1,
        input: serde_json::from_str(include_str!(
            "../../infrastructure/examples/planning/simple.json"
        ))
        .unwrap(),
        t3_project: project,
        model: planning::Model::SolMedium,
        protocol: planning::Protocol::V2,
        workspace: None,
        binding: Some(planning::Binding {
            measurement: None,
            thread,
            turn: turn.clone(),
        }),
        state: planning::State::Running,
    };
    planning::Journal::append(&db, &plan).await.unwrap();
    let worker_id = RunId::new();
    let worker = feature::Run {
        id: worker_id.to_string().parse().unwrap(),
        profile: clarification::Profile::LocalCodex,
        revision: 1,
        repository: path.to_owned(),
        base: "a".repeat(40),
        branch: format!("axiom/{worker_id}"),
        path: path.join("original-worktree"),
        phase: feature::Phase::Bound,
        cancelled: false,
        project: Some(project),
        binding: Some(feature::Binding {
            measurement: None,
            project,
            thread,
            turn,
            status: feature::AgentStatus::Running,
            dispositions: Default::default(),
        }),
        prompt_bytes: None,
        implementation: None,
        delivery: None,
    };
    feature::Journal::append(&db, &worker).await.unwrap();
    fs::write(path.join("deny-discovery"), "").unwrap();
    assert!(matches!(
        client
            .workflow(Command::Revise(Box::new(plan.clone()), Revision::Inspect))
            .await,
        Ok(Reply::Plan(Err(planning::Error::Provider(
            clarification::Error::Denied
        ))))
    ));
    assert_eq!(
        implement(&client, worker.revision, Implementation::Inspect).await,
        Ok(Some(worker.clone()))
    );
    assert_eq!(confidence(path, plan.input.run), Some(false));
    assert_eq!(confidence(path, worker_id), Some(false));
    assert_eq!(
        planning::Journal::generation(&db, plan.input.run)
            .await
            .unwrap(),
        Some(plan)
    );
    assert_eq!(feature::Journal::current(&db).await.unwrap(), Some(worker));
    client.quit(&client.status().await.unwrap()).await.unwrap();
    assert!(engine.0.wait().unwrap().success());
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

#[cfg(target_os = "linux")]
#[path = "reattach/automation.rs"]
mod automation;
