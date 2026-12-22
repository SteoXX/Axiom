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
    fn for_grant(self, _: &Launch) -> Result<Self, axiom_engine::clarification::Error> {
        Ok(self)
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
            measurement: None,
            project: run.project.unwrap(),
            thread: turn.thread,
            turn: turn.turn,
            status: self.status.get(),
            dispositions: Default::default(),
        }))
    }
}

#[tokio::test]
async fn partial_scope_loss_cannot_free_a_running_writers_files_after_restart() {
    for target in [linked::Target::Linked(None), linked::Target::Local] {
        check_restored_scopes(ScopeChange::Narrow(target)).await;
    }
}

#[tokio::test]
async fn empty_scopes_do_not_release_the_catalog_or_the_project() {
    check_restored_scopes(ScopeChange::Clear).await;
}

#[tokio::test]
async fn legacy_grant_holds_the_project_until_the_original_worker_settles() {
    check_restored_scopes(ScopeChange::Legacy).await;
}

#[tokio::test]
async fn changed_scope_before_first_grant_needs_a_new_request() {
    check_restored_scopes(ScopeChange::BeforeGrant).await;
    check_restored_scopes(ScopeChange::MissingApproval).await;
}

enum ScopeChange {
    BeforeGrant,
    MissingApproval,
    Narrow(linked::Target),
    Clear,
    Legacy,
}

async fn check_restored_scopes(change: ScopeChange) {
    use axiom_engine::scheduler::Blocked;
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let Target::Local(source) = &project.repositories[0].registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    let docs = scheduler::graph(&p, &project, &request, &["docs"]).await;
    let independent = scheduler::graph(&p, &project, &request, &["assets"]).await;
    let other = scheduler::project(dir.path(), &p.journal, "Other").await;
    let healthy = scheduler::graph(&p, &other, &request, &["docs"]).await;
    let settings = p
        .journal
        .settings(project.id)
        .await
        .unwrap()
        .effective()
        .unwrap();
    let g = p
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let mut work = task(&g, "src", &[]);
    work.scopes[0].read.push("docs".into());
    work.scopes[0].write.push("docs".into());
    let approved = propose(&p, &g, vec![work], &[]).await;
    let db = p.journal;
    db.enqueue(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let threads = Threads::default();
    let launch = if matches!(
        change,
        ScopeChange::BeforeGrant | ScopeChange::MissingApproval
    ) {
        None
    } else {
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        let root = axiom_infrastructure::worktree_root(dir.path())
            .await
            .unwrap();
        assert_eq!(
            drive(&db, &launch, &threads, Step::Start(&root)).await,
            Ok(Observation::Running)
        );
        for g in [&docs, &independent] {
            db.enqueue(RequestId::new(), g, Default::default(), false)
                .await
                .unwrap();
        }
        assert_eq!(
            scheduler::view(&db, &independent).await.tasks[0].state,
            TaskState::Queued(None)
        );
        Some(launch)
    };
    db.close().await;

    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let result = if matches!(change, ScopeChange::Legacy) {
        sqlx::query(
            "UPDATE schedules SET state=json_remove(state,'$.approved_scopes')
             WHERE run_id=? AND sequence=1",
        )
        .bind(approved.input.run.to_string())
    } else {
        let mut task = approved.plan().unwrap().tasks[0].clone();
        if matches!(
            change,
            ScopeChange::Narrow(_) | ScopeChange::BeforeGrant | ScopeChange::MissingApproval
        ) {
            task.scopes[0].read.pop();
            task.scopes[0].write.pop();
            if let ScopeChange::Narrow(target) = change {
                task.target = target;
            }
        } else {
            task.scopes.clear();
        }
        sqlx::query(
            "UPDATE planning SET state=json_set(state,'$.workspace.plan.tasks[0]',json(?))
                     WHERE run_id=? AND sequence=?",
        )
        .bind(serde_json::to_string(&task).unwrap())
        .bind(approved.input.run.to_string())
        .bind(approved.sequence)
    }
    .execute(&mut connection)
    .await
    .unwrap();
    assert_eq!(result.rows_affected(), 1);
    if matches!(change, ScopeChange::MissingApproval) {
        sqlx::query(
            "UPDATE schedules SET state=json_remove(state,'$.approved_scopes')
             WHERE run_id=? AND sequence=1",
        )
        .bind(approved.input.run.to_string())
        .execute(&mut connection)
        .await
        .unwrap();
    }
    connection.close().await.unwrap();

    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let Some(launch) = launch else {
        let waiting = scheduler::view(&db, &approved).await;
        assert_eq!(
            waiting.tasks[0].state,
            TaskState::Queued(Some(Blocked::InvalidScope))
        );
        let offline = db
            .schedule(approved.input.run, &Default::default())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(offline.tasks[0].state, waiting.tasks[0].state);
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        return;
    };
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, launch.lease.operation);
    assert_eq!(held.lease.slots, 1);
    assert!(!held.may_start());
    let catalog = db.catalog().await.unwrap();
    assert!(catalog.busy(project.id));
    assert!(catalog.active.iter().any(|a| a.run == approved.input.run
        && a.work == axiom_engine::catalog::Work::Implementation(project.repositories[0].id)));
    assert_eq!(
        scheduler::view(&db, &docs).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Files))
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(scheduler::view(&db, &docs).await.tasks[0].attempts, 0);
    db.enqueue(RequestId::new(), &healthy, Default::default(), false)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        other.id
    );
    let TaskState::Active(lease) = scheduler::view(&db, &approved).await.tasks[0].state else {
        panic!("lost active lease")
    };
    assert_eq!(lease.invalid_scope, !matches!(change, ScopeChange::Legacy));
    let lookups = threads.lookups.get();
    let inspected = drive(&db, &held, &threads, Step::Recover).await;
    if !matches!(change, ScopeChange::Legacy) {
        assert_eq!(inspected, Err(feature::Error::Stale));
        assert_eq!(threads.lookups.get(), lookups);
        assert!(db.reserve(&provider()).await.unwrap().is_none());
    } else {
        assert_eq!(inspected, Ok(Observation::Running));
        threads.status.set(AgentStatus::Failed);
        assert_eq!(
            drive(&db, &held, &threads, Step::Inspect).await,
            Ok(Observation::Failed)
        );
        assert_eq!(
            db.reserve(&provider()).await.unwrap().unwrap().task.project,
            project.id
        );
    }
    assert_eq!(threads.launches.get(), 1);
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
        drive(&db, &held, &threads, Step::Recover).await,
        Ok(Observation::Unknown)
    );
    let restored = db.worker_run(operation).await.unwrap().unwrap();
    assert_eq!(restored.id, pending.id);
    assert_eq!(
        restored.binding.as_ref().unwrap().status,
        AgentStatus::Completed
    );
    assert_eq!(
        restored.implementation.as_ref().unwrap().stage,
        Stage::Worker
    );
    assert_eq!(git(&restored.path, &["rev-parse", "HEAD"]), pending.base);
    assert!(!restored.check_path().exists());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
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

#[tokio::test]
async fn restart_inspects_the_original_turn_even_if_its_worktree_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    let operation = launch.lease.operation;
    let before = db.worker_run(operation).await.unwrap().unwrap();
    let relocated = root.join("moved by another application");
    fs::rename(&before.path, &relocated).unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap().pop().unwrap();

    threads.lookup_error.set(Some(ProviderError::Timeout));
    assert_eq!(
        drive(&db, &held, &threads, Step::Recover).await,
        Err(feature::Error::Provider(ProviderError::Timeout))
    );
    use axiom_infrastructure::recovery::{Cause, Notice};
    let notice = Notice::worker(&held, Cause::CheckoutChanged);
    db.save_recovery_notice(&notice).await.unwrap();
    assert!(db.dismiss_terminal_notice(notice.target).await.is_err());
    assert_eq!(
        db.recovery_inbox(None).await.unwrap(),
        std::slice::from_ref(&notice)
    );
    assert!(db.active().await.unwrap()[0].lease.unknown);

    threads.lookup_error.set(None);
    threads.status.set(AgentStatus::Completed);
    let result = drive(&db, &held, &threads, Step::Recover).await;
    assert!(matches!(
        result,
        Err(feature::Error::Unowned | feature::Error::Git)
    ));
    let after = db.worker_run(operation).await.unwrap().unwrap();
    let binding = after.binding.as_ref().unwrap();
    assert_eq!(binding.thread, before.binding.as_ref().unwrap().thread);
    assert_eq!(binding.turn, before.binding.unwrap().turn);
    assert_eq!(binding.status, AgentStatus::Completed);
    assert!(!after.path.exists());
    assert!(!after.check_path().exists());
    assert_eq!(threads.launches.get(), 1);
    assert_eq!(
        fs::read_to_string(relocated.join("src/change.txt")).unwrap(),
        "synthetic change"
    );
    assert_eq!(
        git(&before.repository, &["rev-parse", &before.branch]),
        before.base
    );
    assert_eq!(db.recovery_inbox(None).await.unwrap().len(), 1);
    assert!(db.recovery_inbox(None).await.unwrap()[0].terminal);
    db.dismiss_terminal_notice(notice.target).await.unwrap();
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    assert_eq!(db.worker_run(operation).await.unwrap().unwrap(), after);
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn restart_confirms_the_original_commit_without_running_the_next_check() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    let threads = Threads::default();
    drive(&db, &launch, &threads, Step::Start(&root))
        .await
        .unwrap();
    let op = launch.lease.operation;
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER lose_commit BEFORE INSERT ON worker_steps
         WHEN json_extract(NEW.state,'$.implementation.stage')='Committed'
         BEGIN SELECT RAISE(FAIL, 'lost commit receipt'); END",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    threads.status.set(AgentStatus::Completed);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Storage)
    );
    let pending = db.worker_run(op).await.unwrap().unwrap();
    assert_eq!(
        pending.implementation.as_ref().unwrap().stage,
        Stage::Committing
    );
    let head = git(&pending.path, &["rev-parse", "HEAD"]);
    assert_ne!(head, pending.base);
    sqlx::query("DROP TRIGGER lose_commit")
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, op);
    assert_eq!(
        drive(&db, &held, &threads, Step::Recover).await,
        Ok(Observation::Unknown)
    );
    let receipt = db.worker_run(op).await.unwrap().unwrap();
    let work = receipt.implementation.as_ref().unwrap();
    assert_eq!(work.stage, Stage::Committed);
    assert_eq!(work.candidate.as_ref().unwrap().sha.as_str(), head);
    assert_eq!(receipt.binding, pending.binding);
    assert!(!receipt.check_path().exists());
    assert_eq!(
        git(
            &receipt.path,
            &["rev-list", "--count", &format!("{}..{head}", pending.base)]
        ),
        "1"
    );
    assert_eq!(threads.launches.get(), 1);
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
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let active = db.active().await.unwrap().pop().unwrap();
    assert!(active.lease.cancel_requested);
    threads.lookup_error.set(Some(ProviderError::Unavailable));
    assert_eq!(
        drive(&db, &active, &threads, Step::Recover).await,
        Err(feature::Error::Provider(ProviderError::Unavailable))
    );
    assert!(db.active().await.unwrap()[0].lease.unknown);
    threads.lookup_error.set(None);
    let active = db.active().await.unwrap().pop().unwrap();
    assert_eq!(
        drive(&db, &active, &threads, Step::Recover).await,
        Ok(Observation::Running)
    );
    assert_eq!(db.active().await.unwrap().len(), 1);
    threads.status.set(AgentStatus::Interrupted);
    assert_eq!(
        drive(&db, &active, &threads, Step::Recover).await,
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
    let details = db.task_details(run, &launch.task.id).await.unwrap();
    assert_eq!(details.operation, Some(launch.lease.operation));
    assert_eq!(details.events.first().unwrap().1, "Cancelled");
    assert_eq!(details.events.last().unwrap().1, "Grant");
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
        ProviderError::Timeout,
        ProviderError::Quota,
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
    // A resumed operation cannot inherit the default effort from a missing pin.
    let mut damaged = db.active().await.unwrap().remove(0);
    let mut pins = axiom_engine::profiles::Catalog::default().pins();
    pins.agents.remove(&axiom_engine::profiles::Slot::Worker);
    damaged
        .generation
        .workspace
        .as_mut()
        .unwrap()
        .settings
        .profiles = Some(Box::new(pins));
    assert!(matches!(
        axiom_engine::execution::WorkerThreads::for_grant(worker.clone(), &damaged),
        Err(ProviderError::Denied)
    ));
    assert_eq!(db.active().await.unwrap().len(), 2);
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
    check_only_without_worker_budget(worker).await;
    fs::write(home.join("verified"), "one slot").unwrap();
}

#[cfg(target_os = "linux")]
async fn check_only_without_worker_budget(worker: axiom_providers::WorkerCli) {
    use axiom_engine::profiles::{Change as Edit, Slot};
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let db = &p.journal;
    let repo = &project.repositories[0];
    let Target::Local(source) = &repo.registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    let mut registration = repo.registration.clone();
    registration.checks = vec!["git diff --exit-code".into()];
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    let initial = db.profiles(project.id).await.unwrap();
    let agent = initial.selected(Slot::Worker);
    let mut disabled = agent.definition.clone();
    disabled.budget = 0;
    let updated = db
        .change_profiles(project.id, 0, Edit::Create(agent.role, disabled))
        .await
        .unwrap();
    db.change_profiles(
        project.id,
        updated.revision,
        Edit::Select(Slot::Worker, updated.profiles.last().unwrap().id),
    )
    .await
    .unwrap();
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = p
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let mut check = task(&g, "src", &[]);
    check.role = Role::Verifier;
    check.capabilities.retain(|c| *c != Capability::Write);
    check.scopes[0].write.clear();
    check.checks[0].command = "git diff --exit-code".into();
    let approved = propose(&p, &g, vec![check], &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let grant = db
        .reserve(&worker.pool().await.unwrap())
        .await
        .unwrap()
        .unwrap();
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    assert_eq!(
        drive(db, &grant, worker, Step::Start(&root)).await,
        Ok(Observation::Succeeded)
    );
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn tightened_prompt_limit_stops_worker_before_preparing_its_checkout() {
    use axiom_engine::settings::Limit;

    let dir = tempfile::tempdir().unwrap();
    let (db, launch, root) = admitted(dir.path()).await;
    scheduler::set(
        &db,
        launch.task.project,
        Layer::Project,
        &[(Limit::PromptKiB, 0)],
    )
    .await;
    let threads = Threads::default();
    let Target::Local(source) = &launch.generation.workspace.as_ref().unwrap().registrations[0]
        .registration
        .target
    else {
        unreachable!()
    };
    let worktrees_before = git(source, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&root)).await,
        Err(feature::Error::Provider(ProviderError::Limit))
    );
    assert_eq!(threads.launches.get(), 0);
    assert!(
        db.worker_run(launch.lease.operation)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        git(source, &["worktree", "list", "--porcelain"]),
        worktrees_before
    );
}
