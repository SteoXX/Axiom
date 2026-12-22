//! Approved M4 graph, production SQLite journal and disposable Git checkouts.
//! The only simulated boundary is the T3 worker.
mod alpha;
mod inspection;
use super::{
    scheduler::{provider, view},
    worker::git,
    *,
};
use axiom_engine::{
    clarification::ProjectId,
    execution::WorkerThreads,
    feature::{self, AgentStatus, FeatureThreads, Run},
    parallel::Resources,
    scheduler::{Blocked, Control, Launch, Observation, TaskState},
};
use axiom_infrastructure::{
    integration::Phase,
    worker::{Step, drive},
};
use std::{collections::BTreeMap, fs, path::PathBuf};

const CONTRACT: &str = "contract/version";
const BACKEND: &str = "backend/reply";
const UI: &str = "ui/label";
const VERSION: &str = "filter-v1";
const CONTRACT_CHECK: &str = "git grep -l -F filter-v1 -- contract/version";
const BACKEND_CHECK: &str = "git grep -l -F filter-v1 -- backend/reply";
const UI_CHECK: &str = "git grep -l -F filter-v1 -- ui/label";
const INTEGRATED_CHECKS: [&str; 2] = [
    "git grep -F filter-v1 -- contract/version backend/reply ui/label",
    "git ls-files -- contract/version backend/reply ui/label",
];

struct Threads<'a> {
    file: Option<&'static str>,
    remove: Option<&'static str>,
    prerequisite: Option<&'a str>,
    value: &'a str,
    starts: Cell<usize>,
    drift_before_launch: Option<PathBuf>,
    completed: Cell<bool>,
}

impl<'a> Threads<'a> {
    fn new(file: Option<&'static str>, prerequisite: Option<&'a str>) -> Self {
        Self {
            file,
            remove: None,
            prerequisite,
            value: VERSION,
            starts: Cell::new(0),
            drift_before_launch: None,
            completed: Cell::new(false),
        }
    }
}

impl WorkerThreads for &Threads<'_> {
    fn for_grant(self, _: &Launch) -> Result<Self, axiom_engine::clarification::Error> {
        Ok(self)
    }
}

impl FeatureThreads for &Threads<'_> {
    async fn preflight(&self, _: &Run) -> Result<(), ProviderError> {
        assert!(self.file.is_some(), "unexpected provider preflight");
        Ok(())
    }

    async fn register(&self, run: &Run) -> Result<ProjectId, ProviderError> {
        ProjectId::parse(&run.id.to_string())
    }

    async fn before_launch(&self, _: &Run) -> Result<(), ProviderError> {
        if let Some(path) = &self.drift_before_launch {
            fs::write(path, "unexpected edit").unwrap();
        }
        Ok(())
    }

    async fn launch(&self, run: &Run, _: &str) -> Result<feature::Binding, feature::LaunchError> {
        assert_eq!(self.starts.replace(self.starts.get() + 1), 0);
        let file = self.file.expect("unexpected provider launch");
        assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), run.base);
        if let Some(prerequisite) = self.prerequisite {
            assert_eq!(run.base, prerequisite);
            assert_eq!(git(&run.path, &["show", "HEAD:contract/version"]), VERSION);
            assert_eq!(
                fs::read_to_string(run.path.join(CONTRACT)).unwrap(),
                VERSION
            );
            assert!(!run.path.join(BACKEND).exists() && !run.path.join(UI).exists());
        }
        let output = run.path.join(file);
        fs::create_dir_all(output.parent().unwrap()).unwrap();
        fs::write(output, self.value).unwrap();
        if let Some(remove) = self.remove {
            fs::remove_file(run.path.join(remove)).unwrap();
        }
        Ok(self.find(run).await.unwrap().unwrap())
    }

    async fn find(&self, run: &Run) -> Result<Option<feature::Binding>, ProviderError> {
        assert_eq!(self.starts.get(), 1);
        Ok(Some(feature::Binding {
            measurement: None,
            project: run.project.unwrap(),
            thread: binding().thread,
            turn: TurnId(run.id.to_string()),
            dispositions: Default::default(),
            status: if self.completed.get() {
                AgentStatus::Completed
            } else {
                AgentStatus::Running
            },
        }))
    }
}

async fn enqueue(dir: &Path) -> (SqliteJournal, Generation, PathBuf, String) {
    enqueue_with_review(dir, true).await
}

async fn enqueue_with_review(
    dir: &Path,
    independent: bool,
) -> (SqliteJournal, Generation, PathBuf, String) {
    let (planner, project, request) = setup(dir).await;
    let db = &planner.journal;
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    let Target::Local(source) = registration.target.clone() else {
        unreachable!()
    };
    git(&source, &["commit", "--allow-empty", "-m", "base"]);
    let base = git(&source, &["rev-parse", "HEAD"]);
    fs::create_dir(source.join("contract")).unwrap();
    fs::write(source.join(CONTRACT), "uncommitted source contract").unwrap();
    registration.checks = [CONTRACT_CHECK, BACKEND_CHECK, UI_CHECK]
        .into_iter()
        .chain(INTEGRATED_CHECKS)
        .map(str::to_owned)
        .collect();
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    if !independent {
        let mut prefs = db.settings(project.id).await.unwrap();
        prefs.project.flags.insert(Flag::IndependentReview, false);
        db.save_settings(project.id, prefs.revision, Layer::Project, prefs.project)
            .await
            .unwrap();
    }
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let approved = propose(&planner, &g, fork_tasks(&g), &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    (planner.journal, approved, source, base)
}

fn fork_tasks(g: &Generation) -> Vec<Task> {
    let mut contract = task(g, "contract", &[]);
    contract.checks[0].command = CONTRACT_CHECK.into();
    let mut backend = task(g, "backend", &["contract"]);
    backend.scopes[0].read.push(CONTRACT.into());
    backend.checks[0].command = BACKEND_CHECK.into();
    let mut ui = task(g, "ui", &["contract"]);
    ui.scopes[0].read.push(CONTRACT.into());
    ui.checks[0].command = UI_CHECK.into();
    let mut integration = task(g, "integration", &["backend", "ui"]);
    integration.role = Role::Verifier;
    integration
        .capabilities
        .retain(|cap| *cap != Capability::Write);
    integration.scopes[0].read = vec![".".into()];
    integration.scopes[0].write.clear();
    integration.checks = INTEGRATED_CHECKS
        .into_iter()
        .map(|command| Check {
            command: command.into(),
            ..integration.checks[0].clone()
        })
        .collect();
    vec![contract, backend, ui, integration]
}

async fn reserve(db: &SqliteJournal, expected: &str) -> Launch {
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(launch.task.id.to_string(), expected);
    launch
}

async fn finish(db: &SqliteJournal, launch: &Launch, threads: &Threads<'_>) -> Run {
    threads.completed.set(true);
    assert_eq!(
        drive(db, launch, threads, Step::Inspect).await,
        Ok(Observation::Succeeded)
    );
    db.worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap()
}

fn candidate(run: &Run) -> &str {
    run.implementation
        .as_ref()
        .unwrap()
        .candidate
        .as_ref()
        .unwrap()
        .sha
        .as_str()
}

#[tokio::test]
async fn parallel_writers_share_the_committed_contract_and_retry_a_drifted_suite() {
    let dir = tempfile::Builder::new()
        .prefix("Axiom graph è ")
        .tempdir()
        .unwrap();
    let (db, approved, source, base) = enqueue(dir.path()).await;
    let run = approved.input.run;
    let repo = approved.input.repositories[0].id;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let a = reserve(&db, "contract").await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let contract = Threads::new(Some(CONTRACT), None);
    assert_eq!(
        drive(&db, &a, &contract, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    let contract = finish(&db, &a, &contract).await;
    assert_eq!(contract.base, base);

    let b = reserve(&db, "backend").await;
    let c = reserve(&db, "ui").await;
    let backend = Threads::new(Some(BACKEND), Some(candidate(&contract)));
    let ui = Threads::new(Some(UI), Some(candidate(&contract)));
    let (first, second) = tokio::join!(
        drive(&db, &b, &backend, Step::Start(&root)),
        drive(&db, &c, &ui, Step::Start(&root)),
    );
    assert_eq!(first, Ok(Observation::Running));
    assert_eq!(second, Ok(Observation::Running));
    assert_eq!(db.active().await.unwrap().len(), 2);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    // Completion order is the reverse of the deterministic integration order.
    let ui = finish(&db, &c, &ui).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let backend = finish(&db, &b, &backend).await;
    assert_ne!(backend.path, ui.path);
    assert_ne!(backend.check_path(), ui.check_path());
    // The inspector uses the same durable attempt as the scheduler, even
    // when the two siblings finish in the opposite order.
    let reader = SqliteJournal::open_read_only(dir.path()).await.unwrap();
    let elapsed = reader.durations(approved.input.project).await.unwrap();
    assert!(elapsed.contains_key(&run));
    for (task, file) in [(&b.task.id, BACKEND), (&c.task.id, UI)] {
        let details = reader.task_details(run, task).await.unwrap();
        assert_eq!(details.attempts, 1);
        assert!(details.seconds.is_some());
        assert_eq!(details.files, [file]);
        assert!(details.diff.unwrap().contains(file));
        assert_eq!(details.events.first().unwrap().1, "Succeeded");
        assert_eq!(details.events.last().unwrap().1, "Grant");
    }
    reader.close().await;
    let backend_output = Resources::for_run(&backend, None).output;
    let ui_output = Resources::for_run(&ui, None).output;
    assert_ne!(backend_output, ui_output);
    assert!(backend_output.is_dir() && ui_output.is_dir());
    assert_eq!(
        git(&backend.path, &["rev-parse", "HEAD^"]),
        candidate(&contract)
    );
    assert_eq!(git(&ui.path, &["rev-parse", "HEAD^"]), candidate(&contract));

    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let d = reserve(&db, "integration").await;
    let threads = Threads::new(None, None);
    assert_eq!(
        drive(&db, &d, &threads, Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let operation = d.lease.operation;
    let integration = db.integration(operation).await.unwrap().unwrap();
    assert_eq!(integration.phase, Phase::Passed);
    assert_eq!(
        integration.inputs,
        BTreeMap::from([
            (a.task.id, a.lease.operation),
            (b.task.id.clone(), b.lease.operation),
            (c.task.id, c.lease.operation),
        ])
    );
    let suite = integration.suite.unwrap();
    assert!(suite.passed());
    let checked = suite.copies[&repo].check_path();
    assert_eq!(
        git(&checked, &["rev-parse", "HEAD"]),
        suite.vector[&repo].as_str()
    );
    assert_eq!(
        git(&checked, &["rev-parse", "HEAD^1", "HEAD^2"]),
        format!("{}\n{}", candidate(&backend), candidate(&ui))
    );
    assert_eq!(suite.evidence.len(), INTEGRATED_CHECKS.len());
    for evidence in &suite.evidence {
        assert_eq!(evidence.directory, checked);
        assert_eq!(evidence.exit, Some(0));
    }
    let files = [BACKEND, CONTRACT, UI];
    assert_eq!(
        suite.evidence[0].output.lines().collect::<Vec<_>>(),
        files.map(|name| format!("{name}:{VERSION}"))
    );
    assert_eq!(suite.evidence[1].output.lines().collect::<Vec<_>>(), files);
    assert!(db.revalidate_worker(run, operation).await.unwrap());

    // Drift the backend writer. Its old check and dependent integration both
    // lose their verified status. The contract and UI remain valid.
    fs::write(backend.path.join(BACKEND), "unchecked edit").unwrap();
    assert!(!db.revalidate_worker(run, b.lease.operation).await.unwrap());
    fs::write(backend.path.join(BACKEND), VERSION).unwrap();
    assert_eq!(
        db.revalidate_worker(run, b.lease.operation).await,
        Err(feature::Error::Stale)
    );
    let snapshot = view(&db, &approved).await;
    assert_eq!(snapshot.tasks[0].state, TaskState::Succeeded);
    assert_eq!(snapshot.tasks[1].state, TaskState::Failed);
    assert_eq!(snapshot.tasks[2].state, TaskState::Succeeded);
    assert_eq!(snapshot.tasks[3].state, TaskState::Failed);
    assert_eq!(
        db.revalidate_worker(run, operation).await,
        Err(feature::Error::Stale)
    );
    let backend_task = b.task.id.clone();
    db.control(RequestId::new(), &snapshot, Control::Retry(b.task.id))
        .await
        .unwrap();
    let queued = db.task_details(run, &backend_task).await.unwrap();
    assert!(queued.operation.is_none() && queued.files.is_empty() && queued.diff.is_none());
    let updated_backend = reserve(&db, "backend").await;
    assert_ne!(updated_backend.lease.operation, b.lease.operation);
    let updated_threads = Threads {
        value: "filter-v1 refreshed response",
        ..Threads::new(Some(BACKEND), Some(candidate(&contract)))
    };
    assert_eq!(
        drive(&db, &updated_backend, &updated_threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    let updated = finish(&db, &updated_backend, &updated_threads).await;
    assert_ne!(candidate(&updated), candidate(&backend));
    let details = db
        .task_details(run, &updated_backend.task.id)
        .await
        .unwrap();
    assert_eq!(details.attempts, 2);
    assert!(details.diff.unwrap().contains(updated_threads.value));
    assert_eq!(
        details
            .events
            .iter()
            .filter(|(_, kind)| kind == "Grant")
            .count(),
        1
    );

    let snapshot = view(&db, &approved).await;
    db.control(RequestId::new(), &snapshot, Control::Retry(d.task.id))
        .await
        .unwrap();
    let retry = reserve(&db, "integration").await;
    assert_ne!(retry.lease.operation, operation);
    assert_eq!(
        drive(&db, &retry, &threads, Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    let rerun = db
        .integration(retry.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        rerun.inputs[&updated_backend.task.id],
        updated_backend.lease.operation
    );
    let rerun = rerun.suite.unwrap();
    assert!(rerun.passed());
    let checked_again = rerun.copies[&repo].check_path();
    assert_ne!(rerun.vector, suite.vector);
    assert_ne!(checked_again, checked);
    assert_eq!(
        git(&checked_again, &["rev-parse", "HEAD^1", "HEAD^2"]),
        format!("{}\n{}", candidate(&updated), candidate(&ui))
    );
    assert_eq!(
        fs::read_to_string(checked_again.join(BACKEND)).unwrap(),
        updated_threads.value
    );
    assert_eq!(rerun.evidence.len(), suite.evidence.len());
    assert_eq!(
        git(&checked, &["rev-parse", "HEAD"]),
        suite.vector[&repo].as_str()
    );
    assert!(
        db.revalidate_worker(run, retry.lease.operation)
            .await
            .unwrap()
    );
    assert_ne!(rerun.resources.output, suite.resources.output);
    assert_eq!(threads.starts.get(), 0);
    assert!(db.active().await.unwrap().is_empty());
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), base);
    assert_eq!(
        fs::read_to_string(source.join(CONTRACT)).unwrap(),
        "uncommitted source contract"
    );
    assert!(!source.join(BACKEND).exists() && !source.join(UI).exists());

    // A changed registered command revokes an otherwise byte-identical result.
    let catalog = db.catalog().await.unwrap();
    let mut registration = approved.workspace.as_ref().unwrap().registrations[0]
        .registration
        .clone();
    registration.checks = vec!["git status --porcelain".into()];
    db.change_catalog(
        catalog.revision,
        Change::Update(approved.input.project, repo, registration),
    )
    .await
    .unwrap();
    assert_eq!(
        db.revalidate_worker(run, updated_backend.lease.operation)
            .await,
        Err(feature::Error::Stale)
    );
    let after = view(&db, &approved).await;
    assert_eq!(after.tasks[1].state, TaskState::Failed);
    assert_eq!(after.tasks[3].state, TaskState::Failed);
    assert_eq!(
        db.integration(retry.lease.operation)
            .await
            .unwrap()
            .unwrap()
            .suite
            .unwrap()
            .vector,
        rerun.vector
    );
}

#[tokio::test]
async fn restart_keeps_an_interrupted_join_and_never_repeats_its_check() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

    let dir = tempfile::tempdir().unwrap();
    let (db, approved, source, base) = enqueue(dir.path()).await;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let mut prerequisite = None;
    for (task, file) in [("contract", CONTRACT), ("backend", BACKEND), ("ui", UI)] {
        let launch = reserve(&db, task).await;
        let threads = Threads::new(Some(file), prerequisite.as_deref());
        assert_eq!(
            drive(&db, &launch, &threads, Step::Start(&root)).await,
            Ok(Observation::Running)
        );
        let run = finish(&db, &launch, &threads).await;
        if prerequisite.is_none() {
            prerequisite = Some(candidate(&run).to_owned());
        }
    }

    let launch = reserve(&db, "integration").await;
    let operation = launch.lease.operation;
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER lose_join_receipt BEFORE INSERT ON integration_steps
         WHEN EXISTS (SELECT 1 FROM current_integrations
           WHERE operation=NEW.operation AND json_extract(state,'$.phase')='Checking')
         BEGIN SELECT RAISE(FAIL, 'lost check receipt'); END",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    let threads = Threads::new(None, None);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Storage)
    );
    let pending = db.integration(operation).await.unwrap().unwrap();
    assert_eq!(pending.phase, Phase::Checking);
    let suite = pending.suite.as_ref().unwrap();
    assert!(suite.evidence.is_empty());
    let repo = approved.input.repositories[0].id;
    let copy = suite.copies[&repo].check_path();
    let head = git(&copy, &["rev-parse", "HEAD"]);
    assert_eq!(head, suite.vector[&repo].as_str());
    sqlx::query("DROP TRIGGER lose_join_receipt")
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, operation);
    assert_eq!(
        drive(&db, &held, &threads, Step::Recover).await,
        Ok(Observation::Unknown)
    );
    assert_eq!(db.integration(operation).await.unwrap(), Some(pending));
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), base);
    assert_eq!(threads.starts.get(), 0);
    assert!(
        !db.recover_prelaunch(RequestId::new(), operation)
            .await
            .unwrap()
    );
    let snapshot = view(&db, &approved).await;
    let join = snapshot
        .tasks
        .iter()
        .find(|t| t.id == launch.task.id)
        .unwrap();
    assert_eq!(join.attempts, 1);
    assert!(matches!(join.state, TaskState::Active(l) if l.unknown));
}

#[tokio::test]
async fn cancelling_a_queued_graph_never_creates_a_writer_or_an_integration_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let (db, approved, source, base) = enqueue(dir.path()).await;
    let snapshot = view(&db, &approved).await;
    db.control(RequestId::new(), &snapshot, Control::Cancel)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert!(db.active().await.unwrap().is_empty());
    assert!(
        view(&db, &approved)
            .await
            .tasks
            .iter()
            .all(|task| { task.state == TaskState::Cancelled && task.operation.is_none() })
    );
    assert_eq!(git(&source, &["branch", "--list"]), "* main");
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), base);
}

#[tokio::test]
async fn directory_rename_conflict_preserves_both_writers_and_allows_independent_work() {
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, request) = setup(dir.path()).await;
    let db = &planner.journal;
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    let Target::Local(source) = registration.target.clone() else {
        unreachable!()
    };
    let check = "git diff --exit-code";
    registration.checks = vec![check.into()];
    git(&source, &["config", "merge.directoryRenames", "conflict"]);
    fs::create_dir(source.join("legacy")).unwrap();
    fs::write(source.join("legacy/a"), VERSION).unwrap();
    git(&source, &["add", "legacy/a"]);
    git(&source, &["commit", "-m", "legacy directory"]);
    let base = git(&source, &["rev-parse", "HEAD"]);
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();

    // Both changes fit their exact approved file scopes. Git's directory
    // rename detection finds a conflict when their commits are combined.
    let mut move_file = task(&g, "move", &[]);
    move_file.scopes[0].write = vec!["legacy/a".into(), "next/a".into()];
    move_file.scopes[0].read = move_file.scopes[0].write.clone();
    let mut add_file = task(&g, "write", &[]);
    add_file.scopes[0].write = vec!["legacy/b".into()];
    add_file.scopes[0].read = add_file.scopes[0].write.clone();
    let mut integration = task(&g, "integration", &["move", "write"]);
    let independent = task(&g, "separate", &[]);
    let mut final_check = task(&g, "final", &["integration", "separate"]);
    for (task, reads) in [
        (&mut integration, vec!["legacy".into(), "next".into()]),
        (&mut final_check, vec![".".into()]),
    ] {
        task.role = Role::Verifier;
        task.capabilities.retain(|cap| *cap != Capability::Write);
        task.scopes[0].read = reads;
        task.scopes[0].write.clear();
    }
    let mut tasks = vec![move_file, add_file, integration, independent, final_check];
    for task in &mut tasks {
        task.checks[0].command = check.into();
    }
    let approved = propose(&planner, &g, tasks, &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let moving = reserve(db, "move").await;
    let adding = reserve(db, "write").await;
    let move_threads = Threads {
        remove: Some("legacy/a"),
        ..Threads::new(Some("next/a"), None)
    };
    let add_threads = Threads::new(Some("legacy/b"), None);
    for (launch, threads) in [(&moving, &move_threads), (&adding, &add_threads)] {
        assert_eq!(
            drive(db, launch, threads, Step::Start(&root)).await,
            Ok(Observation::Running)
        );
    }
    let moved = finish(db, &moving, &move_threads).await;
    let added = finish(db, &adding, &add_threads).await;

    let join = reserve(db, "integration").await;
    let threads = Threads::new(None, None);
    assert_eq!(
        drive(db, &join, &threads, Step::Start(&root)).await,
        Ok(Observation::Failed)
    );
    let operation = join.lease.operation;
    let record = db.integration(operation).await.unwrap().unwrap();
    assert_eq!(
        record.phase,
        Phase::Conflict {
            repository: repo.id,
            left: candidate(&moved).to_owned().try_into().unwrap(),
            right: candidate(&added).to_owned().try_into().unwrap(),
        }
    );
    assert_eq!(threads.starts.get(), 0);
    assert!(record.suite.is_none());
    assert!(db.worker_run(operation).await.unwrap().is_none());
    for worker in [&moved, &added] {
        let branch = format!("refs/heads/{}", worker.branch);
        assert_eq!(git(&source, &["rev-parse", &branch]), candidate(worker));
        assert_eq!(git(&worker.path, &["rev-parse", "HEAD"]), candidate(worker));
    }

    let separate = reserve(db, "separate").await;
    let separate_threads = Threads::new(Some("separate/output"), None);
    assert_eq!(
        drive(db, &separate, &separate_threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    finish(db, &separate, &separate_threads).await;
    let schedule = view(db, &approved).await;
    assert_eq!(
        schedule.tasks.iter().map(|t| t.state).collect::<Vec<_>>(),
        [
            TaskState::Succeeded,
            TaskState::Succeeded,
            TaskState::Failed,
            TaskState::Succeeded,
            TaskState::Queued(Some(Blocked::Dependency)),
        ]
    );
    assert!(db.active().await.unwrap().is_empty());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), base);
    assert!(git(&source, &["status", "--porcelain"]).is_empty());
}

#[tokio::test]
async fn failed_project_does_not_cancel_another_projects_original_worker_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (planner, catalog, request) = setup(dir.path()).await;
    let db = &planner.journal;
    let sibling = super::scheduler::project(dir.path(), db, "unrelated").await;
    for project in [&catalog, &sibling] {
        let repo = &project.repositories[0];
        let mut registration = repo.registration.clone();
        let Target::Local(path) = &registration.target else {
            unreachable!()
        };
        git(path, &["commit", "--allow-empty", "-m", "synthetic base"]);
        registration.checks = vec![BACKEND_CHECK.into()];
        let rev = db.catalog().await.unwrap().revision;
        let current = db
            .change_catalog(rev, Change::Update(project.id, repo.id, registration))
            .await
            .unwrap();
        let mut input = request.clone();
        input.request = RequestId::new();
        input.run = RunId::new();
        input.repositories[0].repository = repo.id;
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let generation = planner
            .request(
                current.project(project.id).unwrap(),
                input,
                Model::SolMedium,
                settings,
            )
            .await
            .unwrap();
        // Identical task IDs, relative paths and checks belong to different projects.
        let mut writer = task(&generation, "backend", &[]);
        writer.checks[0].command = BACKEND_CHECK.into();
        let approved = propose(&planner, &generation, vec![writer], &[]).await;
        db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
            .await
            .unwrap();
    }
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let one = reserve(db, "backend").await;
    let two = reserve(db, "backend").await;
    let (good, bad) = if one.task.project == catalog.id {
        (one, two)
    } else {
        (two, one)
    };
    assert_eq!(bad.task.project, sibling.id);
    let primary = Threads::new(Some(BACKEND), None);
    let unrelated = Threads {
        value: "unexpected version",
        ..Threads::new(Some(BACKEND), None)
    };
    let (a, b) = tokio::join!(
        drive(db, &good, &primary, Step::Start(&root)),
        drive(db, &bad, &unrelated, Step::Start(&root)),
    );
    assert_eq!((a, b), (Ok(Observation::Running), Ok(Observation::Running)));
    assert_eq!(db.active().await.unwrap().len(), 2);
    unrelated.completed.set(true);
    assert_eq!(
        drive(db, &bad, &unrelated, Step::Inspect).await,
        Ok(Observation::Failed)
    );
    let failure = db.worker_run(bad.lease.operation).await.unwrap().unwrap();
    let evidence = failure
        .implementation
        .as_ref()
        .unwrap()
        .evidence
        .as_ref()
        .unwrap();
    assert_eq!(evidence.exit, Some(1));
    let original = db.worker_run(good.lease.operation).await.unwrap().unwrap();
    assert_ne!(failure.path, original.path);
    planner.journal.close().await;

    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let active = db.active().await.unwrap();
    assert_eq!(active.len(), 1);
    let restored = &active[0];
    assert_eq!(restored.lease.operation, good.lease.operation);
    assert!(!restored.may_start());
    let verified = finish(&db, restored, &primary).await;
    assert_eq!(original.id, verified.id);
    assert_eq!(
        git(&verified.check_path(), &["rev-parse", "HEAD"]),
        candidate(&verified)
    );
    assert_ne!(evidence.directory, verified.check_path());
    assert_eq!(
        db.worker_run(bad.lease.operation).await.unwrap(),
        Some(failure)
    );
    assert_eq!((primary.starts.get(), unrelated.starts.get()), (1, 1));
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn verification_counts_only_the_completion_verdict_for_each_receipt() {
    // An invalidated dependency and a timeout both produce a failed receipt.
    for exit in [Some(0), None] {
        replay_failed_check(exit).await;
    }
}

async fn replay_failed_check(exit: Option<i32>) {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, request) = setup(dir.path()).await;
    let db = &planner.journal;
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let generation = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let mut check = task(&generation, "check", &[]);
    check.role = Role::Verifier;
    check.capabilities.retain(|c| *c != Capability::Write);
    check.scopes[0].write.clear();
    let approved = propose(&planner, &generation, vec![check], &[]).await;
    db.enqueue(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let grant = reserve(db, "check").await;
    let op = grant.lease.operation;
    assert!(grant.routing.is_none());
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let receipts = [
        serde_json::json!({"exit":0,"checkout_changed":false}),
        serde_json::json!({"exit":exit,"checkout_changed":false}),
    ];
    for (revision, (phase, n)) in [
        ("Checking", 0),
        ("Preparing", 1),
        ("Checking", 1),
        ("Failed", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let state = serde_json::json!({
            "operation":op,"phase":phase,"suite":{
                "stale":phase=="Failed" && exit.is_some(),"evidence":&receipts[..n]
            }
        });
        sqlx::query("INSERT INTO integration_steps(operation,revision,state) VALUES(?,?,?)")
            .bind(op.to_string())
            .bind((revision + 1) as i64)
            .bind(state.to_string())
            .execute(&mut conn)
            .await
            .unwrap();
        if phase == "Checking" {
            let totals = db.analytics(project.id).await.unwrap().totals();
            assert_eq!(totals.checks_failed, 0);
        }
    }
    let report = db.analytics(project.id).await.unwrap();
    let exported: serde_json::Value = serde_json::from_str(&report.export_json().unwrap()).unwrap();
    assert_eq!(exported["runs"][0]["checks_failed"], 1);
    let totals = report.totals();
    assert_eq!((totals.checks_passed, totals.checks_failed), (1, 1));
    // Only the planner used a model. A verifier grant has no model reservation.
    assert_eq!(totals.providers.len(), 1);
    assert_eq!(totals.providers[0].reservations, 1);
}
