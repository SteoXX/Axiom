//! Run the local worker against a disposable Git repository and deterministic
//! T3 observations. These tests use no provider credentials or network.
use super::{scheduler::provider, *};
use axiom_engine::{
    clarification::ProjectId,
    feature::{self, AgentStatus, FeatureThreads, Phase, Run},
    implementation::Stage,
    scheduler::{Control, Launch, Observation, TaskState},
};
use axiom_infrastructure::worker::{Step, drive};
use std::{cell::RefCell, fs, path::PathBuf, process::Command};

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

async fn admitted(dir: &Path) -> (SqliteJournal, Launch, PathBuf) {
    let (p, a, request) = setup(dir).await;
    let repo = &a.repositories[0];
    let Target::Local(source) = &repo.registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    fs::write(source.join("private"), "do not copy").unwrap();
    let mut registration = repo.registration.clone();
    registration.checks = vec!["git diff --exit-code".into()];
    let project = p
        .journal
        .change_catalog(2, Change::Update(a.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    let settings = p.journal.settings(a.id).await.unwrap().effective().unwrap();
    let g = p
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let mut work = task(&g, "src", &[]);
    work.checks[0].command = "git diff --exit-code".into();
    let approved = propose(&p, &g, vec![work], &[]).await;
    p.journal
        .enqueue(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let launch = p.journal.reserve(&provider()).await.unwrap().unwrap();
    let root = axiom_infrastructure::worktree_root(dir).await.unwrap();
    (p.journal, launch, root)
}

struct Threads {
    path: RefCell<Option<PathBuf>>,
    status: Cell<AgentStatus>,
    lose_receipt: bool,
    launches: Cell<usize>,
    lookups: Cell<usize>,
    qualification_error: Option<ProviderError>,
    preflight_error: Option<ProviderError>,
    lookup_error: Cell<Option<ProviderError>>,
    wrong_turn: Cell<bool>,
    file: &'static str,
}

impl Default for Threads {
    fn default() -> Self {
        Self {
            path: Default::default(),
            status: Cell::new(AgentStatus::Running),
            lose_receipt: false,
            launches: Cell::new(0),
            lookups: Cell::new(0),
            qualification_error: None,
            preflight_error: None,
            lookup_error: Cell::new(None),
            wrong_turn: Cell::new(false),
            file: "src/change.txt",
        }
    }
}

impl axiom_engine::execution::WorkerThreads for &Threads {
    fn for_grant(self, _: &Launch) -> Self {
        self
    }
}

impl FeatureThreads for &Threads {
    async fn preflight(&self, _: &Run) -> Result<(), ProviderError> {
        self.preflight_error.map_or(Ok(()), Err)
    }

    async fn register(&self, run: &Run) -> Result<ProjectId, ProviderError> {
        assert_eq!(run.phase, Phase::Registering);
        ProjectId::parse("01111111-2222-4333-a444-555555555555")
    }

    async fn launch(
        &self,
        run: &Run,
        brief: &str,
    ) -> Result<feature::Binding, feature::LaunchError> {
        assert_eq!(run.phase, Phase::Launching);
        if let Some(error) = self.qualification_error {
            return Err(feature::LaunchError::Unsent(error));
        }
        self.launches.set(self.launches.get() + 1);
        assert!(
            self.path.replace(Some(run.path.clone())).is_none(),
            "second worker launch"
        );
        assert!(brief.contains("Implement src") && brief.contains("Filter by date"));
        assert!(!brief.contains("git diff --exit-code"));
        assert!(!run.path.join("private").exists());
        assert_eq!(git(&run.path, &["rev-parse", "HEAD"]), run.base);
        let path = run.path.join(self.file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "synthetic change").unwrap();
        if self.lose_receipt {
            return Err(feature::LaunchError::PossiblySent(ProviderError::Timeout));
        }
        Ok(self
            .find(run)
            .await
            .map_err(feature::LaunchError::PossiblySent)?
            .unwrap())
    }

    async fn find(&self, run: &Run) -> Result<Option<feature::Binding>, ProviderError> {
        self.lookups.set(self.lookups.get() + 1);
        assert_eq!(self.path.borrow().as_ref(), Some(&run.path));
        if let Some(error) = self.lookup_error.get() {
            return Err(error);
        }
        let mut turn = binding();
        if self.wrong_turn.get() {
            turn.turn.0.push_str("-other");
        }
        Ok(Some(feature::Binding {
            project: run.project.unwrap(),
            thread: turn.thread,
            turn: turn.turn,
            status: self.status.get(),
        }))
    }
}

#[tokio::test]
async fn lost_launch_is_inspected_once_and_checked_on_the_exact_disposable_commit() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads {
        lose_receipt: true,
        ..Default::default()
    };
    let operation = launch.lease.operation;
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Provider(ProviderError::Timeout))
    );
    assert_eq!(threads.launches.get(), 1);
    let held = db.active().await.unwrap().pop().unwrap();
    assert!(held.lease.unknown);
    assert_eq!(held.lease.operation, operation);
    assert!(
        !db.recover_prelaunch(RequestId::new(), operation)
            .await
            .unwrap()
    );
    let pending = db.worker_run(operation).await.unwrap().unwrap();
    assert_eq!(pending.phase, Phase::Launching);
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, operation);
    assert_eq!(
        drive(&db, &held, &threads, Step::Start(&root)).await,
        Err(feature::Error::Stale)
    );
    threads.status.set(AgentStatus::Completed);
    assert_eq!(
        drive(&db, &held, &threads, Step::Inspect).await,
        Ok(Observation::Succeeded)
    );
    assert_eq!(threads.launches.get(), 1);
    let saved = db.worker_run(operation).await.unwrap().unwrap();
    assert_eq!(saved.id, pending.id);
    let work = saved.implementation.as_ref().unwrap();
    assert_eq!(work.stage, Stage::Passed);
    let candidate = work.candidate.as_ref().unwrap();
    assert_eq!(candidate.files, ["src/change.txt"]);
    let evidence = work.evidence.as_ref().unwrap();
    assert_eq!(evidence.exit, Some(0));
    assert_eq!(evidence.directory, saved.check_path());
    for path in [&saved.path, &evidence.directory] {
        assert_eq!(git(path, &["rev-parse", "HEAD"]), candidate.sha.as_str());
        assert_eq!(git(path, &["rev-parse", "HEAD^"]), pending.base);
    }
    assert_eq!(git(&saved.repository, &["rev-parse", "HEAD"]), pending.base);
    assert_eq!(
        fs::read_to_string(saved.repository.join("private")).unwrap(),
        "do not copy"
    );
    assert!(db.active().await.unwrap().is_empty());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let id = launch.generation.input.run;
    assert!(db.revalidate_worker(id, operation).await.unwrap());
    let history = db.history(launch.task.project).await.unwrap();
    let entry = &history.entries[0];
    let check = entry.evidence.as_ref().unwrap();
    assert!(entry.revision > launch.generation.sequence);
    assert_eq!(check.head, candidate.sha);
    assert_eq!(check.exit_code, Some(0));
    assert_eq!(check.command, "git diff --exit-code");
    assert!(check.passed);
    fs::write(saved.path.join("untracked"), "changed").unwrap();
    let mut connection = reject_event(dir.path()).await;
    assert_eq!(
        db.revalidate_worker(id, operation).await,
        Err(feature::Error::Storage)
    );
    sqlx::query("DROP TRIGGER reject_event")
        .execute(&mut connection)
        .await
        .unwrap();
    assert!(!db.revalidate_worker(id, operation).await.unwrap());
    assert_eq!(
        db.revalidate_worker(id, operation).await,
        Err(feature::Error::Stale)
    );
    assert_eq!(
        db.schedule(id, &provider()).await.unwrap().unwrap().tasks[0].state,
        TaskState::Failed
    );
    assert_eq!(db.worker_run(operation).await.unwrap().unwrap(), saved);
}

async fn replace_stored_plan(dir: &Path, g: &Generation) {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let result = sqlx::query("UPDATE planning SET state=? WHERE run_id=? AND sequence=?")
        .bind(serde_json::to_string(g).unwrap())
        .bind(g.input.run.to_string())
        .bind(g.sequence)
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(result.rows_affected(), 1);
    conn.close().await.unwrap();
}

#[tokio::test]
async fn restored_linked_lease_stays_unknown_without_blocking_a_healthy_project() {
    use super::scheduler::{graph, project, view};
    use axiom_engine::planning::review::LocalBindingError;
    use axiom_engine::scheduler::{Error as ScheduleError, Provider};
    enum Damage {
        WrongRegistration,
        Linked,
        WrongProject,
        EmptyScopes,
    }
    use Damage::*;
    for damage in [WrongRegistration, Linked, WrongProject, EmptyScopes] {
        let started = matches!(damage, Linked | WrongProject | EmptyScopes);
        let dir = tempfile::tempdir().unwrap();
        let (p, a, request) = setup(dir.path()).await;
        let db = &p.journal;
        let b = project(dir.path(), db, "Other").await;
        for pr in [&a, &b] {
            let Target::Local(source) = &pr.repositories[0].registration.target else {
                unreachable!()
            };
            git(source, &["commit", "--allow-empty", "-m", "base"]);
            let g = graph(&p, pr, &request, &["src"]).await;
            db.enqueue(RequestId::new(), &g, Default::default(), false)
                .await
                .unwrap();
        }
        let overlap = graph(&p, &a, &request, &["src"]).await;
        db.enqueue(RequestId::new(), &overlap, Default::default(), false)
            .await
            .unwrap();
        let root = axiom_infrastructure::worktree_root(dir.path())
            .await
            .unwrap();
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        assert_eq!(launch.task.project, a.id);
        let op = launch.lease.operation;
        let threads = Threads::default();
        if started {
            assert_eq!(
                drive(db, &launch, &threads, Step::Start(&root)).await,
                Ok(Observation::Running)
            );
            assert!(!db.active().await.unwrap()[0].lease.unknown);
        }
        let before = db.worker_run(op).await.unwrap();
        let lookups = threads.lookups.get();
        p.journal.close().await;

        // A saved plan may be unreadable by the local worker even though
        // the original reservation still owns its slots and resources.
        let mut g = launch.generation.clone();
        let workspace = g.workspace.as_mut().unwrap();
        let task = &mut workspace.plan.as_mut().unwrap().tasks[0];
        match damage {
            WrongRegistration => {
                workspace.registrations[0].id = axiom_engine::ids::RepositoryId::new()
            }
            Linked => {
                g.input.repositories[0].project = b.id;
                task.target = linked::Target::Linked(None);
            }
            WrongProject => task.project = b.id,
            EmptyScopes => task.scopes.clear(),
        }
        replace_stored_plan(dir.path(), &g).await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let held = db.active().await.unwrap().pop().unwrap();
        assert_eq!(held.lease.operation, op);
        assert_eq!(
            held.generation.check_local_bindings(),
            Err(if matches!(damage, Linked) {
                LocalBindingError::LinkedTarget
            } else {
                LocalBindingError::Mismatch
            })
        );
        assert!(held.lease.unknown && !held.may_start());
        assert_eq!(
            view(&db, &g).await.tasks[0].state,
            TaskState::Active(held.lease)
        );
        let catalog = db.catalog().await.unwrap();
        assert!(catalog.busy(a.id));
        assert!(!catalog.busy(b.id));
        for change in [Change::Archive(a.id), Change::Remove(a.id)] {
            assert_eq!(
                db.change_catalog(catalog.revision, change).await,
                Err(axiom_engine::catalog::Error::Busy)
            );
        }
        assert!(!db.recover_prelaunch(RequestId::new(), op).await.unwrap());
        assert_eq!(
            db.observe(op, Observation::Succeeded).await,
            Err(ScheduleError::Invalid)
        );
        assert_eq!(
            drive(&db, &held, &threads, Step::Inspect).await,
            Err(feature::Error::InvalidInput)
        );
        assert_eq!(
            drive(&db, &launch, &threads, Step::Start(&root)).await,
            Err(feature::Error::InvalidInput)
        );
        assert_eq!(db.worker_run(op).await.unwrap(), before);
        assert_eq!(threads.lookups.get(), lookups);
        assert_eq!(threads.launches.get(), usize::from(started));

        // A second run still conflicts with the original worker even
        // when its saved task no longer names any files.
        let pending = view(&db, &overlap).await;
        assert_eq!(
            pending.tasks[0].state,
            TaskState::Queued(Some(axiom_engine::scheduler::Blocked::Files))
        );
        assert_eq!(pending.tasks[0].attempts, 0);
        assert!(pending.tasks[0].operation.is_none());
        assert!(db.reserve(&Provider::local(1)).await.unwrap().is_none());
        let next = db.reserve(&Provider::local(2)).await.unwrap().unwrap();
        assert!(next.may_start());
        assert_eq!(next.task.project, b.id);
        let other = Threads::default();
        assert_eq!(
            drive(&db, &next, &other, Step::Start(&root)).await,
            Ok(Observation::Running)
        );
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let recovered = db
            .active()
            .await
            .unwrap()
            .into_iter()
            .find(|l| l.lease.operation == next.lease.operation)
            .unwrap();
        assert!(!recovered.may_start());
        assert_eq!(
            drive(&db, &recovered, &other, Step::Inspect).await,
            Ok(Observation::Running)
        );
        assert_eq!(other.launches.get(), 1);
        assert_eq!(db.active().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn missing_graph_or_original_task_blocks_scheduling_without_releasing_the_lease() {
    use axiom_engine::scheduler::Error as ScheduleError;
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, _) = admitted(dir.path()).await;
    let op = launch.lease.operation;
    let mut missing_plan = launch.generation.clone();
    missing_plan.workspace.as_mut().unwrap().plan = None;
    let mut missing_task = launch.generation.clone();
    missing_task
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0]
        .id = "replacement".to_owned().try_into().unwrap();
    for g in [missing_plan, missing_task] {
        replace_stored_plan(dir.path(), &g).await;
        assert_eq!(db.active().await, Err(ScheduleError::Storage));
        assert_eq!(db.reserve(&provider()).await, Err(ScheduleError::Storage));
        assert_eq!(
            db.recover_prelaunch(RequestId::new(), op).await,
            Err(ScheduleError::Storage)
        );
        assert_eq!(
            db.observe(op, Observation::Failed).await,
            Err(ScheduleError::Storage)
        );
    }
    replace_stored_plan(dir.path(), &launch.generation).await;
    let held = db.active().await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].lease, launch.lease);
    assert!(!held[0].may_start());
}

#[tokio::test]
async fn linked_revalidation_refuses_the_route_without_revoking_existing_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    let run = launch.generation.input.run;
    let op = launch.lease.operation;
    drive(&db, &launch, &threads, Step::Start(&root))
        .await
        .unwrap();
    threads.status.set(AgentStatus::Completed);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Ok(Observation::Succeeded)
    );
    let before = db.schedule(run, &provider()).await.unwrap().unwrap();
    let saved = db.worker_run(op).await.unwrap().unwrap();
    // A local evidence check would now fail with a Git error and revoke the pass.
    git(&saved.repository, &["branch", "-m", "renamed"]);
    let mut g = launch.generation.clone();
    g.input.repositories[0].target = linked::Target::Linked(None);
    replace_stored_plan(dir.path(), &g).await;
    assert_eq!(
        db.revalidate_worker(run, op).await,
        Err(feature::Error::InvalidInput)
    );
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap(),
        before
    );
    assert_eq!(db.worker_run(op).await.unwrap().unwrap(), saved);
    replace_stored_plan(dir.path(), &launch.generation).await;
    assert_eq!(
        db.revalidate_worker(run, op).await,
        Err(feature::Error::Git)
    );
}

#[tokio::test]
async fn inspection_cannot_start_a_grant_and_recovery_fences_the_original_owner() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(
        drive(&db, &held, &threads, Step::Start(&root)).await,
        Err(feature::Error::Stale)
    );
    assert!(
        db.recover_prelaunch(RequestId::new(), held.lease.operation)
            .await
            .unwrap()
    );
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Stale)
    );
    assert!(db.active().await.unwrap().is_empty());
    assert!(threads.path.borrow().is_none());
    let s = db
        .schedule(launch.generation.input.run, &provider())
        .await
        .unwrap()
        .unwrap();
    db.control(RequestId::new(), &s, Control::Retry(launch.task.id.clone()))
        .await
        .unwrap();
    let next = db.reserve(&provider()).await.unwrap().unwrap();
    assert_ne!(next.lease.operation, held.lease.operation);
    assert_eq!(
        drive(&db, &next, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
}

#[tokio::test]
async fn out_of_scope_file_never_gets_a_check_or_passing_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads {
        file: "src-other/change.txt",
        ..Default::default()
    };
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    threads.status.set(AgentStatus::Completed);
    let active = db.active().await.unwrap().pop().unwrap();
    assert_eq!(
        drive(&db, &active, &threads, Step::Inspect).await,
        Ok(Observation::Failed)
    );
    let saved = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.implementation.as_ref().unwrap().evidence.is_none());
    assert!(!saved.check_path().exists());
    assert!(!saved.repository.join(threads.file).exists());
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn active_cancel_keeps_the_lease_and_changes_until_the_original_thread_stops() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    let run = launch.generation.input.run;
    let s = db.schedule(run, &provider()).await.unwrap().unwrap();
    db.control(RequestId::new(), &s, Control::Cancel)
        .await
        .unwrap();
    let active = db.active().await.unwrap().pop().unwrap();
    assert!(active.lease.cancel_requested);
    assert_eq!(
        drive(&db, &active, &threads, Step::Inspect).await,
        Ok(Observation::Running)
    );
    assert_eq!(db.active().await.unwrap().len(), 1);
    threads.status.set(AgentStatus::Interrupted);
    assert_eq!(
        drive(&db, &active, &threads, Step::Inspect).await,
        Ok(Observation::Cancelled)
    );
    assert!(db.active().await.unwrap().is_empty());
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap().tasks[0].state,
        TaskState::Cancelled
    );
    let saved = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.implementation.as_ref().unwrap().candidate.is_none());
    assert_eq!(
        fs::read_to_string(saved.path.join(threads.file)).unwrap(),
        "synthetic change"
    );
}

#[tokio::test]
async fn stale_payload_and_prelaunch_cancellation_cannot_start_a_worker() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    let mut changed = launch.clone();
    changed.generation.input.brief = "substitute".into();
    assert_eq!(
        drive(&db, &changed, &threads, Step::Start(&root)).await,
        Err(feature::Error::Stale)
    );
    let s = db
        .schedule(launch.generation.input.run, &provider())
        .await
        .unwrap()
        .unwrap();
    db.control(RequestId::new(), &s, Control::Cancel)
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Cancelled)
    );
    assert!(db.active().await.unwrap().is_empty());
    assert!(threads.path.borrow().is_none());
}

async fn reject_event(dir: &Path) -> sqlx::SqliteConnection {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER reject_event BEFORE INSERT ON schedules
         BEGIN SELECT RAISE(FAIL, 'test write failure'); END",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    connection
}

#[tokio::test]
async fn observation_write_failure_preserves_the_original_intent_and_reports_storage() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    let mut connection = reject_event(dir.path()).await;
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Storage)
    );
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, launch.lease.operation);
    assert!(held.lease.unknown);
    assert_eq!(
        db.worker_run(held.lease.operation)
            .await
            .unwrap()
            .unwrap()
            .phase,
        Phase::Bound
    );
    sqlx::query("DROP TRIGGER reject_event")
        .execute(&mut connection)
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &held, &threads, Step::Inspect).await,
        Ok(Observation::Running)
    );
    assert!(!db.active().await.unwrap()[0].lease.unknown);
}

#[tokio::test]
async fn stale_and_unavailable_inspections_keep_the_lease_and_the_specific_error() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    threads.wrong_turn.set(true);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Stale)
    );
    assert!(db.active().await.unwrap()[0].lease.unknown);
    threads.wrong_turn.set(false);
    for error in [
        ProviderError::Unavailable,
        ProviderError::ProjectAmbiguous,
        ProviderError::NativeRequest,
    ] {
        assert_eq!(
            drive(&db, &launch, &threads, Step::Inspect).await,
            Ok(Observation::Running)
        );
        threads.lookup_error.set(Some(error));
        assert_eq!(
            drive(&db, &launch, &threads, Step::Inspect).await,
            Err(feature::Error::Provider(error))
        );
        let held = db.active().await.unwrap().pop().unwrap();
        assert_eq!(held.lease.operation, launch.lease.operation);
        assert!(held.lease.unknown);
        threads.lookup_error.set(None);
    }
}

#[tokio::test]
async fn expired_final_qualification_records_rejection_without_sending_a_turn() {
    for cause in [ProviderError::ProjectAmbiguous, ProviderError::Unavailable] {
        let dir = tempfile::tempdir().unwrap();
        let (db, launch, root) = admitted(dir.path()).await;
        let threads = Threads {
            qualification_error: Some(cause),
            ..Default::default()
        };
        assert_eq!(
            drive(&db, &launch, &threads, Step::Start(&root)).await,
            Err(feature::Error::Provider(cause))
        );
        assert_eq!(threads.launches.get(), 0);
        assert!(threads.path.borrow().is_none());
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let op = launch.lease.operation;
        let saved = db.worker_run(op).await.unwrap().unwrap();
        assert_eq!(saved.phase, Phase::Rejected);
        assert!(saved.project.is_some());
        assert!(saved.binding.is_none());
        assert!(db.active().await.unwrap().is_empty());
        let run = launch.generation.input.run;
        let schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
        assert_eq!(schedule.tasks[0].state, TaskState::Failed);
        assert_eq!(schedule.tasks[0].operation, Some(op));
        assert!(db.reserve(&provider()).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn rejected_worker_profile_surfaces_the_cause_and_never_launches() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads {
        preflight_error: Some(ProviderError::ProjectAmbiguous),
        ..Default::default()
    };
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Provider(ProviderError::ProjectAmbiguous))
    );
    assert!(threads.path.borrow().is_none());
    assert!(db.active().await.unwrap().is_empty());
    assert_eq!(
        db.schedule(launch.generation.input.run, &provider())
            .await
            .unwrap()
            .unwrap()
            .tasks[0]
            .state,
        TaskState::Failed
    );
}

#[tokio::test]
async fn missing_base_revokes_the_pass_even_after_the_branch_is_restored() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    let run = launch.generation.input.run;
    let op = launch.lease.operation;
    drive(&db, &launch, &threads, Step::Start(&root))
        .await
        .unwrap();
    threads.status.set(AgentStatus::Completed);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Ok(Observation::Succeeded)
    );
    let saved = db.worker_run(op).await.unwrap().unwrap();
    let base = git(&saved.repository, &["branch", "--show-current"]);
    assert!(db.revalidate_worker(run, op).await.unwrap());
    git(&saved.repository, &["branch", "-m", "renamed"]);
    assert_eq!(
        db.revalidate_worker(run, op).await,
        Err(feature::Error::Git)
    );
    let entry = db
        .history(launch.task.project)
        .await
        .unwrap()
        .entries
        .remove(0);
    assert!(!entry.evidence.unwrap().passed);
    git(&saved.repository, &["branch", "-m", &base]);
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        db.revalidate_worker(run, op).await,
        Err(feature::Error::Stale)
    );
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap().tasks[0].state,
        TaskState::Failed
    );
    assert_eq!(db.worker_run(op).await.unwrap().unwrap(), saved);
}

#[tokio::test]
async fn missing_base_after_a_completed_check_releases_the_lease_and_reports_git() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    drive(&db, &launch, &threads, Step::Start(&root))
        .await
        .unwrap();
    threads.status.set(AgentStatus::Completed);
    // Stop between recording the check and applying the terminal observation.
    let mut connection = reject_event(dir.path()).await;
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Storage)
    );
    let saved = db
        .worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.implementation.as_ref().unwrap().stage, Stage::Passed);
    sqlx::query("DROP TRIGGER reject_event")
        .execute(&mut connection)
        .await
        .unwrap();
    git(&saved.repository, &["branch", "-m", "renamed"]);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Git)
    );
    assert!(db.active().await.unwrap().is_empty());
    let run = launch.generation.input.run;
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap().tasks[0].state,
        TaskState::Failed
    );
    let entry = db
        .history(launch.task.project)
        .await
        .unwrap()
        .entries
        .remove(0);
    assert!(!entry.evidence.unwrap().passed);
}

#[tokio::test]
async fn missing_base_before_commit_keeps_capacity_until_the_provider_stops() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    drive(&db, &launch, &threads, Step::Start(&root))
        .await
        .unwrap();
    let op = launch.lease.operation;
    let saved = db.worker_run(op).await.unwrap().unwrap();
    git(&saved.repository, &["branch", "-m", "renamed"]);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Ok(Observation::Running)
    );
    assert_eq!(db.active().await.unwrap()[0].lease.operation, op);
    threads.status.set(AgentStatus::Completed);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Git)
    );
    assert!(db.active().await.unwrap().is_empty());
    assert!(
        db.worker_run(op)
            .await
            .unwrap()
            .unwrap()
            .implementation
            .unwrap()
            .candidate
            .is_none()
    );
}

/// Exercise the production CLI adapter in a child test process, with its own
/// disposable home and launcher. No mutation of the test runner environment.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn stale_pool_grants_cannot_launch_on_the_restarted_server() {
    use super::scheduler::{graph, project};
    use std::os::unix::fs::PermissionsExt;
    const CHILD: &str = "AXIOM_TEST_POOL_RESTART_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let cli = home.path().join("synthetic-t3");
        fs::create_dir(home.path().join("userdata")).unwrap();
        fs::write(
            &cli,
            r#"#!/bin/sh
case "$*" in
  --version) echo 't3 v0.1.16';;
  --help) printf 'SUBCOMMANDS\n  thread\n';;
  'thread --help') printf 'SUBCOMMANDS\n  start\n  list\n  send\n  show\n';;
  'thread '*" --help") printf 't3 thread %s [flags]\nFLAGS\n  --json\n  --project\n' "$2";;
  'thread list --project 00000000-0000-0000-0000-000000000000 --json') echo '[]';;
  'policy show') cat "$T3CODE_HOME/current";;
  *) echo unexpected >> "$T3CODE_HOME/effects"; exit 1;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "review_tests::worker::stale_pool_grants_cannot_launch_on_the_restarted_server",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("AXIOM_T3_PATH", &cli)
            .env("T3CODE_HOME", home.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(home.path().join("verified").is_file());
        assert!(!home.path().join("effects").exists());
        return;
    }
    let home = PathBuf::from(std::env::var_os("T3CODE_HOME").unwrap());
    assert_eq!(
        std::env::var_os("AXIOM_T3_PATH").unwrap(),
        home.join("synthetic-t3")
    );
    let restart = |pid, slots| {
        let policy = format!(
            "No managed policy on this machine. Every setting belongs to the user.\n\nThe running server (pid {pid}, started now) runs without a policy, as installed."
        );
        fs::write(home.join("current"), &policy).unwrap();
        fs::write(
            home.join("axiom-worker-policy"),
            format!("axiom-single-worker-v2\n{slots}\n{policy}\n"),
        )
        .unwrap();
    };
    restart(1, 2);
    let worker = axiom_providers::T3
        .local()
        .await
        .unwrap()
        .1
        .unwrap()
        .worker();
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Other").await;
    for pr in [&a, &b] {
        let Target::Local(source) = &pr.repositories[0].registration.target else {
            unreachable!()
        };
        git(source, &["commit", "--allow-empty", "-m", "base"]);
        let g = graph(&p, pr, &request, &["src"]).await;
        db.enqueue(RequestId::new(), &g, Default::default(), false)
            .await
            .unwrap();
    }
    let old = worker.pool().await.unwrap();
    assert_eq!(old.capacity, 2);
    restart(2, 1);
    let grants = [
        db.reserve(&old).await.unwrap().unwrap(),
        db.reserve(&old).await.unwrap().unwrap(),
    ];
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let current = worker.pool().await.unwrap();
    assert_eq!(current.capacity, 1);
    for grant in &grants {
        assert_eq!(grant.instance(), old.instance.as_ref());
        assert_ne!(grant.instance(), current.instance.as_ref());
        assert_eq!(
            drive(db, grant, worker.clone(), Step::Start(&root)).await,
            Err(feature::Error::Provider(ProviderError::ProjectAmbiguous))
        );
        let snapshot = db
            .schedule(grant.generation.input.run, &current)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.tasks[0].state, TaskState::Failed);
        db.control(
            RequestId::new(),
            &snapshot,
            Control::Retry(grant.task.id.clone()),
        )
        .await
        .unwrap();
    }
    assert!(db.active().await.unwrap().is_empty());
    assert_eq!(
        db.reserve(&current).await.unwrap().unwrap().instance(),
        current.instance.as_ref()
    );
    assert!(db.reserve(&current).await.unwrap().is_none());
    fs::write(home.join("verified"), "one slot").unwrap();
}
