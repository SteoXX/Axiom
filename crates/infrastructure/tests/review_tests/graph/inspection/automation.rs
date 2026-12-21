use super::*;
use axiom_engine::{scheduler::State as Queue, settings::Limit};
use axiom_infrastructure::automation::State as Consent;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

async fn plan(
    dir: &Path,
    impacts: &[Impact],
    prefs: Overrides,
) -> (SqliteJournal, SqliteJournal, Generation) {
    let (mut planner, project, request) = setup(dir).await;
    let db = planner.journal.clone();
    let run = request.run;
    planner.journal = db.clone().with_feature_automation(run, RequestId::new());
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    let Target::Local(source) = &registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    registration.checks = vec![CONTRACT_CHECK.into()];
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    let settings = db
        .save_settings(project.id, 0, Layer::Project, prefs)
        .await
        .unwrap()
        .effective()
        .unwrap();
    let running = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Planning));
    let mut owner = task(&running, "contract", &[]);
    owner.checks[0].command = CONTRACT_CHECK.into();
    let g = propose(&planner, &running, vec![owner], impacts).await;
    (db, planner.journal, g)
}

async fn enqueue(owner: &SqliteJournal, g: &Generation) {
    owner
        .enqueue_local(RequestId::new(), g, Default::default(), false)
        .await
        .unwrap();
    assert_eq!(
        owner.automation(g.input.run).await.unwrap(),
        Some(Consent::Executing)
    );
}

#[tokio::test]
async fn consent_cannot_override_consequential_plan_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let (db, owner, g) = plan(
        dir.path(),
        &[Impact::ConsequentialData],
        Overrides::default(),
    )
    .await;
    assert_eq!(g.plan().unwrap().disposition, review::Disposition::Awaiting);
    assert!(
        owner
            .enqueue_local(RequestId::new(), &g, Default::default(), false)
            .await
            .is_err()
    );
    owner.finish_automation().await.unwrap();
    assert_eq!(
        db.automation(g.input.run).await.unwrap(),
        Some(Consent::Stopped)
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn pauses_and_policy_changes_expire_the_grant_but_not_the_original_plan() {
    for profile_pause in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (db, owner, g) = plan(dir.path(), &[], Overrides::default()).await;
        let run = g.input.run;
        enqueue(&owner, &g).await;
        if profile_pause {
            db.pause_engine(0, true).await.unwrap();
            db.pause_engine(1, false).await.unwrap();
        } else {
            let set = super::super::super::scheduler::set;
            set(
                &db,
                g.input.project,
                Layer::NextRun,
                &[(Limit::Attempts, 0)],
            )
            .await;
            assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Executing));
            set(
                &db,
                g.input.project,
                Layer::Project,
                &[(Limit::Attempts, 0)],
            )
            .await;
            set(
                &db,
                g.input.project,
                Layer::Project,
                &[(Limit::Attempts, 2)],
            )
            .await;
        }
        assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        let paused = db.schedule(run, &provider()).await.unwrap().unwrap();
        assert_eq!(paused.state, Queue::Paused);
        db.control(RequestId::new(), &paused, Control::Resume)
            .await
            .unwrap();
        assert!(db.reserve(&provider()).await.unwrap().is_some());
        assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
    }
}

#[tokio::test]
async fn storage_failure_during_stop_fences_the_unstarted_queue() {
    let dir = tempfile::tempdir().unwrap();
    let (db, owner, g) = plan(dir.path(), &[], Overrides::default()).await;
    enqueue(&owner, &g).await;
    let mut fault = reject_stop(dir.path()).await;
    assert_eq!(
        owner.finish_automation().await,
        Err(feature::Error::Storage)
    );
    assert!(db.reserve(&provider()).await.is_err());
    assert!(db.active().await.unwrap().is_empty());
    sqlx::query("DROP TRIGGER reject_stop")
        .execute(&mut fault)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        db.automation(g.input.run).await.unwrap(),
        Some(Consent::Stopped)
    );
    assert_eq!(
        db.schedule(g.input.run, &provider())
            .await
            .unwrap()
            .unwrap()
            .state,
        Queue::Paused
    );
}

#[tokio::test]
async fn revoke_after_review_excludes_fixes_without_spending_an_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let (db, owner, g) = plan(dir.path(), &[], Overrides::default()).await;
    let run = g.input.run;
    enqueue(&owner, &g).await;
    writer(dir.path(), &db, VERSION, true).await;
    let reviewer = Reviewer::reporting(VERSION);
    owner.start_review(run, &reviewer).await.unwrap().unwrap();
    db.revoke_automation(run).await.unwrap();
    let review = owner.inspect_review(run, &reviewer).await.unwrap();
    assert!(review.repairable());
    assert_eq!(
        owner.repair_review(run, review.revision).await,
        Err(feature::Error::Stale)
    );
    owner.finish_automation().await.unwrap();
    assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Revoked));
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn zero_automatic_cycles_does_not_skip_the_independent_review() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Overrides::default();
    prefs.limits.insert(Limit::RepairCycles, 0);
    let (db, owner, g) = plan(dir.path(), &[], prefs).await;
    let run = g.input.run;
    enqueue(&owner, &g).await;
    writer(dir.path(), &db, VERSION, true).await;
    let reviewer = Reviewer::reporting(VERSION);
    owner.start_review(run, &reviewer).await.unwrap().unwrap();
    let review = owner.inspect_review(run, &reviewer).await.unwrap();
    if review.repairable() {
        assert_eq!(
            owner
                .repair_review(run, review.revision)
                .await
                .unwrap()
                .stage,
            Stage::Exhausted
        );
    } else {
        assert_eq!(review.stage, Stage::Exhausted);
    }
    owner.finish_automation().await.unwrap();
    assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
    assert_eq!(reviewer.starts.get(), 1);
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

async fn reject_stop(dir: &Path) -> SqliteConnection {
    let mut fault = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER reject_stop BEFORE UPDATE ON feature_automation
        BEGIN SELECT RAISE(ABORT,'storage failure'); END",
    )
    .execute(&mut fault)
    .await
    .unwrap();
    fault
}

async fn siblings(dir: &Path) -> (SqliteJournal, SqliteJournal, RunId, Launch) {
    let (mut planner, project, request) = setup(dir).await;
    let db = planner.journal.clone();
    let run = request.run;
    planner.journal = db.clone().with_feature_automation(run, RequestId::new());
    let Target::Local(source) = &project.repositories[0].registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolMedium, settings)
        .await
        .unwrap();
    let tasks = vec![
        task(&g, "first", &[]),
        task(&g, "second", &[]),
        task(&g, "join", &["first", "second"]),
    ];
    let g = propose(&planner, &g, tasks, &[]).await;
    enqueue(&planner.journal, &g).await;
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    let remaining = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert!(
        remaining
            .tasks
            .iter()
            .any(|t| t.state == TaskState::Queued(None))
    );
    (db, planner.journal, run, launch)
}

#[tokio::test]
async fn failed_and_uncertain_workers_stop_before_sibling_admission() {
    for outcome in [Observation::Failed, Observation::Unknown] {
        let dir = tempfile::tempdir().unwrap();
        let (db, _owner, run, launch) = siblings(dir.path()).await;
        assert!(launch.lease.unknown);
        db.observe(launch.lease.operation, outcome).await.unwrap();
        assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
        assert_eq!(
            db.schedule(run, &provider()).await.unwrap().unwrap().state,
            Queue::Paused
        );
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        assert_eq!(
            db.active().await.unwrap().len(),
            usize::from(outcome == Observation::Unknown)
        );
    }
}

#[tokio::test]
async fn rolled_back_worker_stop_cannot_launch_a_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _owner, run, launch) = siblings(dir.path()).await;
    let mut fault = reject_stop(dir.path()).await;
    assert!(
        db.observe(launch.lease.operation, Observation::Failed)
            .await
            .is_err()
    );
    assert!(db.reserve(&provider()).await.is_err());
    sqlx::query("DROP TRIGGER reject_stop")
        .execute(&mut fault)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
    let active = db.active().await.unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].lease.operation, launch.lease.operation);
}

#[tokio::test]
async fn failed_preparation_lookup_fences_grant_even_when_stop_write_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _owner, run, launch) = siblings(dir.path()).await;
    let mut fault = reject_stop(dir.path()).await;
    // No integration has been recorded. This fails before settle() runs.
    let threads = Threads::new(None, None);
    assert_eq!(
        drive(&db, &launch, &threads, Step::Inspect).await,
        Err(feature::Error::Storage)
    );
    assert!(db.reserve(&provider()).await.is_err());
    sqlx::query("DROP TRIGGER reject_stop")
        .execute(&mut fault)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.automation(run).await.unwrap(), Some(Consent::Stopped));
    assert_eq!(
        db.active().await.unwrap()[0].lease.operation,
        launch.lease.operation
    );
}
