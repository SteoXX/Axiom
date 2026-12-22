//! One approved local check, with an offline T3 policy fixture. The command
//! waits on a file so the test can close every client while the check runs.
use super::*;
use axiom_background::ScheduleCommand;
use axiom_engine::{
    catalog::{Change, Registration, Target},
    clarification::{Error as ProviderError, ProjectId, ThreadId, TurnId},
    ids::{RequestId, RunId},
    linked,
    planning::{self, *},
    scheduler::{Control, Provider, State as ScheduleState, TaskState},
};
use axiom_infrastructure::SqliteJournal;
use std::{fs, os::unix::fs::PermissionsExt};

fn cli(dir: &Path) {
    fs::create_dir(dir.join("userdata")).unwrap();
    let cli = dir.join("fixture-cli");
    fs::write(
        &cli,
        r#"#!/bin/sh
case "$*" in
  --version)
    if test -f "$T3CODE_HOME/timeout-discovery"; then
      exec sleep 120
    fi
    if test -f "$T3CODE_HOME/hold-discovery"; then
      touch "$T3CODE_HOME/discovering"
      for i in $(seq 1 400); do
        if ! test -f "$T3CODE_HOME/hold-discovery"; then break; fi
        sleep .02
      done
    fi
    echo 't3 v0.1.16';;
  --help) printf 'SUBCOMMANDS\n  thread\n';;
  'thread --help') printf 'SUBCOMMANDS\n  start\n  list\n  send\n  show\n';;
  'thread '*" --help") printf 't3 thread %s [flags]\nFLAGS\n  --json\n  --project\n' "$2";;
  'thread list --project 00000000-0000-0000-0000-000000000000 --json') echo '[]';;
  'policy show') tail -n 1 "$T3CODE_HOME/axiom-worker-policy";;
  *) echo unexpected >> "$T3CODE_HOME/unexpected"; exit 1;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(cli, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.join("axiom-worker-policy"),
        "axiom-single-worker-v2\n1\nNo managed policy on this machine. Every setting belongs to the user. The running server (pid 1, started now) runs without a policy, as installed.\n").unwrap();
}

#[tokio::test]
async fn setup_reports_only_a_live_worker_receipt_and_never_adopts_an_existing_server() {
    use axiom_background::{
        setup::Service,
        workflows::{Command as Workflow, Reply},
    };
    use axiom_engine::provider::Readiness;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let mut host = Host::start(dir);
    let client = connect(dir).await;
    let Reply::Discovery(Ok((report, local)), checks) =
        client.workflow(Workflow::Discover).await.unwrap()
    else {
        panic!("discovery failed")
    };
    assert!(local);
    assert_eq!(report.server, Readiness::Ready);
    assert_eq!(report.provider, Readiness::Unverified);
    assert_eq!(checks.worker_slots, Some(1));
    assert_ne!(checks.service, Service::Owned);
    assert!(matches!(
        client
            .workflow(Workflow::Service(
                checks.revision,
                axiom_background::setup::Action::Start
            ))
            .await,
        Ok(Reply::Service(Err(_)))
    ));
    fs::write(dir.join("userdata/settings.json"), "{}").unwrap();
    let Reply::Discovery(Ok((_, true)), checks) =
        client.workflow(Workflow::Discover).await.unwrap()
    else {
        panic!("settings must not hide CLI discovery");
    };
    assert_eq!(checks.worker_slots, None);
    assert!(!dir.join("unexpected").exists());
    client.quit(&client.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}

struct Plan {
    writer: bool,
}

impl PlanningThreads for Plan {
    async fn preflight(&self, _: &Generation) -> Result<(), ProviderError> {
        Ok(())
    }
    async fn launch(&self, _: &Generation) -> Result<Binding, axiom_engine::feature::LaunchError> {
        Ok(Binding {
            measurement: None,
            thread: ThreadId::try_from("mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned())
                .unwrap(),
            turn: TurnId("turn-1".into()),
        })
    }
    async fn launch_absent(&self, _: &Generation) -> Result<bool, ProviderError> {
        unreachable!()
    }
    async fn inspect(&self, g: &Generation) -> Result<(Binding, Response), ProviderError> {
        let repo = &g.input.repositories[0];
        let task = Task {
            id: "check".to_owned().try_into().unwrap(),
            title: "Check".into(),
            objective: "Run the approved check".into(),
            outputs: vec!["Receipt".into()],
            dependencies: vec![],
            project: g.input.project,
            target: linked::Target::Local,
            role: if self.writer {
                Role::Developer
            } else {
                Role::Verifier
            },
            capabilities: if self.writer {
                vec![Capability::Read, Capability::Write, Capability::Check]
            } else {
                vec![Capability::Read, Capability::Check]
            },
            scopes: vec![Scope {
                repository: repo.id,
                read: vec![".".into()],
                write: repo.write.clone(),
            }],
            checks: vec![Check {
                criterion: 1.try_into().unwrap(),
                repository: repo.id,
                command: repo.commands[0].clone(),
            }],
        };
        Ok((
            self.launch(g).await.expect("infallible fixture"),
            Response::Proposed(Proposal::Assessed {
                rationale: "Single independent check".into(),
                tasks: vec![task],
                impacts: Default::default(),
            }),
        ))
    }
}

async fn approved(dir: &Path) -> (SqliteJournal, Generation) {
    approved_plan(dir, false).await
}

async fn approved_plan(dir: &Path, writer: bool) -> (SqliteJournal, Generation) {
    let repo = dir.join("original checkout");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args([
                    "-c",
                    "user.name=Axiom",
                    "-c",
                    "user.email=axiom@example.invalid",
                    "-c",
                    "commit.gpgsign=false"
                ])
                .args(args)
                .status()
                .unwrap()
                .success()
        )
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(
        repo.join("verify.sh"),
        r#"set -eu
echo start >> "$T3CODE_HOME/checks"
for i in $(seq 1 400); do
  if test -f "$T3CODE_HOME/release"; then exit 0; fi
  sleep .05
done
exit 1
"#,
    )
    .unwrap();
    git(&["add", "verify.sh"]);
    git(&["commit", "-qm", "fixture"]);
    let db = SqliteJournal::open(dir).await.unwrap();
    let t3 = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let owner = db
        .change_catalog(0, Change::Create("Fixture".into(), Some(t3)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let project = db
        .change_catalog(
            1,
            Change::Attach(
                owner,
                Registration {
                    profile: None,
                    target: Target::Local(repo),
                    base: "main".into(),
                    checks: vec!["sh verify.sh".into()],
                },
            ),
        )
        .await
        .unwrap()
        .projects
        .remove(0);
    let settings = db.settings(owner).await.unwrap().effective().unwrap();
    let planner = Planner {
        journal: db,
        threads: Plan { writer },
    };
    let request = planning::review::Request {
        request: RequestId::new(),
        run: RunId::new(),
        brief: "Check the repository".into(),
        criteria: vec!["One check passes".into()],
        conventions: "Shell".into(),
        repositories: vec![Scope {
            repository: project.repositories[0].id,
            read: vec![".".into()],
            write: if writer {
                vec!["verify.sh".into()]
            } else {
                vec![]
            },
        }],
        impacts: Default::default(),
    };
    let running = planner
        .request(&project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let generation = planner.inspect(running.input.run).await.unwrap();
    assert!(generation.plan().is_some(), "{:?}", generation.state);
    (planner.journal, generation)
}

#[tokio::test]
async fn active_check_survives_all_windows_and_new_clients_cannot_duplicate_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let (db, g) = approved(dir).await;
    let run = g.input.run;
    let mut host = Host::start(dir);
    let first = connect(dir).await;
    let initial = first.status().await.unwrap();
    first
        .schedule(ScheduleCommand::Enqueue(
            Box::new(g.clone()),
            Default::default(),
        ))
        .await
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while !dir.join("checks").exists() {
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("check did not start");
    drop(first);
    let lease = db.active().await.unwrap().remove(0).lease;
    let mut contender = Host::start(dir);
    let reopened = connect(dir).await;
    contender.stopped().await;
    assert_eq!(reopened.status().await.unwrap().instance, initial.instance);
    // A second client cannot inspect an operation while its original
    // scheduler transition still owns the foreground checker.
    let target = axiom_infrastructure::recovery::Target::Worker(run, lease.operation);
    assert!(matches!(
        reopened
            .workflow(axiom_background::workflows::Command::Recover(target))
            .await,
        Ok(axiom_background::workflows::Reply::Recovery(Err(
            axiom_engine::scheduler::Error::Stale
        )))
    ));
    assert_eq!(
        db.active().await.unwrap()[0].lease.operation,
        lease.operation
    );
    assert!(
        reopened
            .schedule(ScheduleCommand::Enqueue(Box::new(g), Default::default()))
            .await
            .is_err()
    );
    let pool = Provider::local(1);
    let current = db.schedule(run, &pool).await.unwrap().unwrap();
    reopened
        .schedule(ScheduleCommand::Control(current.clone(), Control::Pause))
        .await
        .unwrap();
    let paused = db.schedule(run, &pool).await.unwrap().unwrap();
    assert_eq!(paused.state, ScheduleState::Paused);
    assert!(
        reopened
            .schedule(ScheduleCommand::Control(current, Control::Cancel))
            .await
            .is_err()
    );
    reopened
        .schedule(ScheduleCommand::Control(paused, Control::Resume))
        .await
        .unwrap();
    drop(reopened);
    fs::write(dir.join("release"), "").unwrap();
    timeout(Duration::from_secs(10), async {
        while !db.active().await.unwrap().is_empty() {
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("check did not finish in background");
    let last = connect(dir).await;
    let done = db.schedule(run, &pool).await.unwrap().unwrap();
    assert_eq!(done.tasks[0].state, TaskState::Succeeded);
    assert_eq!(done.tasks[0].attempts, 1);
    let totals = db.analytics(done.project).await.unwrap().totals();
    assert_eq!((totals.checks_passed, totals.checks_failed), (1, 0));
    assert_eq!(totals.providers[0].reservations, 1);
    assert_eq!(fs::read_to_string(dir.join("checks")).unwrap(), "start\n");
    assert!(!dir.join("unexpected").exists());
    last.quit(&last.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}

#[tokio::test]
async fn cancel_preserves_the_active_lease_and_quit_drains_the_check() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let (db, g) = approved(dir).await;
    let run = g.input.run;
    let mut host = Host::start(dir);
    let client = connect(dir).await;
    let paused = client
        .pause(&client.status().await.unwrap(), true)
        .await
        .unwrap();
    assert_eq!(
        client
            .schedule(ScheduleCommand::Enqueue(
                Box::new(g.clone()),
                Default::default()
            ))
            .await,
        Err(axiom_background::Error::Paused)
    );
    assert!(
        db.schedule(run, &Provider::local(1))
            .await
            .unwrap()
            .is_none()
    );
    let resumed = client.pause(&paused, false).await.unwrap();
    client
        .schedule(ScheduleCommand::Enqueue(Box::new(g), Default::default()))
        .await
        .unwrap();
    timeout(Duration::from_secs(10), async {
        while !dir.join("checks").exists() {
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("check did not start");
    let pool = Provider::local(1);
    let current = db.schedule(run, &pool).await.unwrap().unwrap();
    client
        .schedule(ScheduleCommand::Control(current, Control::Cancel))
        .await
        .unwrap();
    let lease = db.active().await.unwrap().remove(0).lease;
    assert!(lease.cancel_requested);
    client.quit(&resumed).await.unwrap();
    assert!(
        timeout(Duration::from_millis(150), client.wait_for_shutdown())
            .await
            .is_err()
    );
    assert!(host.0.try_wait().unwrap().is_none());
    fs::write(dir.join("release"), "").unwrap();
    client.wait_for_shutdown().await.unwrap();
    host.stopped().await;
    let cancelled = db.schedule(run, &pool).await.unwrap().unwrap();
    assert_eq!(cancelled.state, ScheduleState::Cancelled);
    // Cancelling the run superseded this in-flight check. Its successful
    // process exit is retained as evidence but cannot grant a task pass.
    assert_eq!(cancelled.tasks[0].state, TaskState::Failed);
    assert!(db.active().await.unwrap().is_empty());
    let record = db.integration(lease.operation).await.unwrap().unwrap();
    assert_eq!(record.suite.unwrap().evidence[0].exit, Some(0));
    assert_eq!(fs::read_to_string(dir.join("checks")).unwrap(), "start\n");
    assert!(!dir.join("unexpected").exists());
}

#[tokio::test]
async fn admission_waits_for_the_first_outstanding_lease_scan() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let (db, generation) = approved(dir).await;
    db.enqueue_local(RequestId::new(), &generation, Default::default(), true)
        .await
        .unwrap();
    // Simulate process loss after reservation but before a launch receipt.
    db.reserve(&Provider::local(1)).await.unwrap().unwrap();
    fs::write(dir.join("hold-discovery"), "").unwrap();
    let mut host = Host::start(dir);
    timeout(Duration::from_secs(10), async {
        while !dir.join("discovering").exists() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("no receipt scan");
    let client = Client::attach(dir).await.unwrap();
    assert!(client.status().await.unwrap().reconciling);
    let operation = db.active().await.unwrap()[0].lease.operation;
    let target = axiom_infrastructure::recovery::Target::Worker(generation.input.run, operation);
    assert!(matches!(
        client
            .workflow(axiom_background::workflows::Command::Recover(target))
            .await,
        Err(axiom_background::Error::Reconciling)
    ));
    assert!(matches!(
        client
            .workflow(axiom_background::workflows::Command::Clarify(
                0,
                axiom_background::workflows::Clarify::Inspect
            ))
            .await,
        Err(axiom_background::Error::Reconciling)
    ));
    assert_eq!(
        client
            .schedule(ScheduleCommand::Enqueue(
                Box::new(generation),
                Default::default()
            ))
            .await,
        Err(axiom_background::Error::Reconciling)
    );
    fs::remove_file(dir.join("hold-discovery")).unwrap();
    let ready = connect(dir).await;
    ready.quit(&ready.status().await.unwrap()).await.unwrap();
    host.stopped().await;
    assert!(!dir.join("checks").exists());
    assert!(!dir.join("unexpected").exists());
}

mod receipt {
    use super::*;
    pub(super) enum LaunchReceipt {
        Lost,
        Completed,
    }

    use axiom_engine::{
        execution::WorkerThreads,
        feature::{self, FeatureThreads, LaunchError},
        scheduler::{Launch, Observation},
    };
    use axiom_infrastructure::{
        worker::{Step, drive},
        worktree_root,
    };

    impl WorkerThreads for LaunchReceipt {
        fn for_grant(self, _: &Launch) -> Result<Self, axiom_engine::clarification::Error> {
            Ok(self)
        }
    }

    impl FeatureThreads for LaunchReceipt {
        async fn register(&self, run: &feature::Run) -> Result<ProjectId, ProviderError> {
            ProjectId::parse(&run.id.to_string())
        }

        async fn launch(
            &self,
            run: &feature::Run,
            _: &str,
        ) -> Result<feature::Binding, LaunchError> {
            match self {
                LaunchReceipt::Lost => Err(LaunchError::PossiblySent(ProviderError::Unavailable)),
                LaunchReceipt::Completed => {
                    fs::write(run.path.join("verify.sh"), "exit 0").unwrap();
                    Ok(feature::Binding {
                        measurement: None,
                        project: run.project.unwrap(),
                        thread: ThreadId::try_from(run.id.to_string()).unwrap(),
                        turn: TurnId("original".into()),
                        status: feature::AgentStatus::Completed,
                        dispositions: Default::default(),
                    })
                }
            }
        }

        async fn find(&self, _: &feature::Run) -> Result<Option<feature::Binding>, ProviderError> {
            unreachable!("the fixture only establishes the launch receipt")
        }
    }
    pub(super) async fn scheduled_writer(
        dir: &Path,
        receipt: LaunchReceipt,
    ) -> (SqliteJournal, Launch) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        cli(dir);
        let (db, generation) = approved_plan(dir, true).await;
        db.enqueue_local(RequestId::new(), &generation, Default::default(), true)
            .await
            .unwrap();
        let launch = db.reserve(&Provider::local(1)).await.unwrap().unwrap();
        let root = worktree_root(dir).await.unwrap();
        let expected = match receipt {
            LaunchReceipt::Lost => Err(feature::Error::Provider(ProviderError::Unavailable)),
            LaunchReceipt::Completed => Ok(Observation::Running),
        };
        assert_eq!(
            drive(&db, &launch, receipt, Step::Start(&root)).await,
            expected
        );
        (db, launch)
    }
}
use receipt::{LaunchReceipt, scheduled_writer};

#[tokio::test]
async fn paused_recovery_keeps_the_completed_worker_visible_until_verification() {
    use axiom_infrastructure::recovery::Cause;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let (db, launch) = scheduled_writer(dir, LaunchReceipt::Completed).await;
    db.pause_engine(db.engine_control().await.unwrap().0, true)
        .await
        .unwrap();
    let mut host = Host::start(dir);
    let client = connect(dir).await;
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].cause, Cause::WorkerReady);
    assert!(!notices[0].terminal);
    assert_eq!(
        db.active().await.unwrap()[0].lease.operation,
        launch.lease.operation
    );
    let saved = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.implementation.unwrap().candidate.is_none());
    assert!(!dir.join("checks").exists());
    client.quit(&client.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}

#[tokio::test]
async fn a_discovery_timeout_stays_distinct_after_the_scheduler_scan() {
    use axiom_engine::{feature, scheduler::Error as ScheduleError};
    use axiom_infrastructure::recovery::{Cause, Target};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let (db, launch) = scheduled_writer(dir, LaunchReceipt::Lost).await;
    let generation = &launch.generation;
    let operation = launch.lease.operation;
    assert_eq!(
        db.worker_run(operation).await.unwrap().unwrap().phase,
        feature::Phase::Launching
    );

    fs::write(dir.join("timeout-discovery"), "").unwrap();
    let mut host = Host::start(dir);
    // Both the startup and scheduling probes exercise the real 15-second
    // discovery deadline. Wait for the second probe before reading the notice.
    let client = timeout(Duration::from_secs(45), async {
        loop {
            if let Ok(client) = Client::attach(dir).await
                && let Ok(status) = client.status().await
                && !status.reconciling
                && !status.working
                && status.worker_error == Some(ScheduleError::Offline)
            {
                break client;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("scheduler did not settle the timeout");
    let notices = db.recovery_inbox(None).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].target,
        Target::Worker(generation.input.run, operation)
    );
    assert_eq!(notices[0].cause, Cause::Timeout);
    assert!(db.active().await.unwrap()[0].lease.unknown);
    assert!(!dir.join("unexpected").exists());
    client.quit(&client.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}

#[tokio::test]
async fn inspection_cannot_take_over_an_automatic_review_from_another_window() {
    use axiom_background::workflows::{
        Command, Reply,
        review::{Action, Request},
    };
    use axiom_engine::feature::Error;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let (db, generation) = approved(dir).await;
    let run = generation.input.run;
    let mut host = Host::start(dir);
    let owner = connect(dir).await;
    let viewer = connect(dir).await;
    fs::write(dir.join("release"), "").unwrap();
    owner
        .schedule(ScheduleCommand::Enqueue(
            Box::new(generation),
            Default::default(),
        ))
        .await
        .unwrap();
    let done = timeout(Duration::from_secs(10), async {
        loop {
            let schedule = db
                .schedule(run, &Provider::local(1))
                .await
                .unwrap()
                .unwrap();
            if schedule.tasks[0].state == TaskState::Succeeded
                && !owner.status().await.unwrap().working
            {
                break schedule;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let request = Request {
        run,
        sequence: done.sequence,
        revision: None,
        limits: db.review_limits(run).await.unwrap(),
    };
    // Stop the real IPC action in provider discovery. A second window must
    // never reach the provider or advance this run's review revision.
    fs::write(dir.join("hold-discovery"), "").unwrap();
    let automatic = tokio::spawn(async move {
        owner
            .workflow(Command::Review(request, Action::Automatic))
            .await
    });
    timeout(Duration::from_secs(10), async {
        while !dir.join("discovering").exists() {
            assert!(!automatic.is_finished());
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let inspect = || viewer.workflow(Command::Review(request, Action::Inspect));
    assert!(matches!(
        timeout(Duration::from_secs(2), inspect()).await.unwrap(),
        Ok(Reply::Effect(Err(Error::Busy)))
    ));
    fs::remove_file(dir.join("hold-discovery")).unwrap();
    // The local check did not edit the checkout. This releases the permit
    // through the normal NoChanges failure, without launching a reviewer.
    assert!(matches!(
        automatic.await.unwrap(),
        Ok(Reply::Effect(Err(Error::NoChanges)))
    ));
    assert!(matches!(
        inspect().await,
        Ok(Reply::Effect(Err(Error::Stale)))
    ));
    assert!(db.review(run).await.unwrap().is_none());
    assert!(!dir.join("unexpected").exists());
    viewer.quit(&viewer.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}

#[tokio::test]
async fn active_time_edits_are_serialized_across_clients_and_do_not_launch_a_turn() {
    use axiom_background::workflows::{Command as Edit, Reply};
    use axiom_engine::analytics::{ActiveTime, Error, Method, Work};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    cli(dir);
    let (db, g) = approved(dir).await;
    let project = g.input.project;
    let run = g.input.run;
    let mut host = Host::start(dir);
    let first = connect(dir).await;
    let second = connect(dir).await;
    let edit = |seconds| {
        Edit::ActiveTime(
            project,
            run,
            Work {
                revision: 0,
                active: Some(ActiveTime {
                    seconds,
                    method: Method::Measured,
                }),
            },
        )
    };
    let (a, b) = tokio::join!(first.workflow(edit(64)), second.workflow(edit(120)));
    let mut winner = None;
    for answer in [a, b] {
        let Reply::ActiveTime(reply) = answer.unwrap() else {
            panic!("unexpected reply")
        };
        match reply {
            Ok(work) => assert!(winner.replace(work).is_none()),
            Err(e) => assert_eq!(e, Error::Stale),
        }
    }
    let saved = winner.unwrap();
    assert_eq!(saved.revision, 1);
    let report = db.analytics(project).await.unwrap();
    assert_eq!(report.runs[0].work, saved);
    assert_eq!(report.totals().providers[0].reservations, 1);
    assert!(!dir.join("unexpected").exists());
    first.quit(&first.status().await.unwrap()).await.unwrap();
    host.stopped().await;
}
