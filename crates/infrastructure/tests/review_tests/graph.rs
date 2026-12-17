//! Approved M4 graph, production SQLite journal and disposable Git checkouts.
//! The only simulated boundary is the T3 worker.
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
    scheduler::{Control, Launch, Observation, TaskState},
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
    "git grep -l -F filter-v1 -- contract/version backend/reply ui/label",
    "git ls-files -- contract/version backend/reply ui/label",
];

struct Threads<'a> {
    file: Option<&'static str>,
    prerequisite: Option<&'a str>,
    value: &'static str,
    starts: Cell<usize>,
    completed: Cell<bool>,
}

impl<'a> Threads<'a> {
    fn new(file: Option<&'static str>, prerequisite: Option<&'a str>) -> Self {
        Self {
            file,
            prerequisite,
            value: VERSION,
            starts: Cell::new(0),
            completed: Cell::new(false),
        }
    }
}

impl WorkerThreads for &Threads<'_> {
    fn for_grant(self, _: &Launch) -> Self {
        self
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
        Ok(self.find(run).await.unwrap().unwrap())
    }

    async fn find(&self, run: &Run) -> Result<Option<feature::Binding>, ProviderError> {
        assert_eq!(self.starts.get(), 1);
        Ok(Some(feature::Binding {
            project: run.project.unwrap(),
            thread: binding().thread,
            turn: TurnId(run.id.to_string()),
            status: if self.completed.get() {
                AgentStatus::Completed
            } else {
                AgentStatus::Running
            },
        }))
    }
}

async fn enqueue(dir: &Path) -> (SqliteJournal, Generation, PathBuf, String) {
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
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let mut contract = task(&g, "contract", &[]);
    contract.checks[0].command = CONTRACT_CHECK.into();
    let mut backend = task(&g, "backend", &["contract"]);
    backend.scopes[0].read.push(CONTRACT.into());
    backend.checks[0].command = BACKEND_CHECK.into();
    let mut ui = task(&g, "ui", &["contract"]);
    ui.scopes[0].read.push(CONTRACT.into());
    ui.checks[0].command = UI_CHECK.into();
    let mut integration = task(&g, "integration", &["backend", "ui"]);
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
    let approved = propose(&planner, &g, vec![contract, backend, ui, integration], &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    (planner.journal, approved, source, base)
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
        assert_eq!(
            evidence.output.lines().collect::<Vec<_>>(),
            [BACKEND, CONTRACT, UI]
        );
    }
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
    db.control(RequestId::new(), &snapshot, Control::Retry(b.task.id))
        .await
        .unwrap();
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
