//! The controller may lose its product grant during provider preflight,
//! even if the schedule is already finished and its sequence did not change.
use super::*;
use axiom_engine::{
    ids::RequestId,
    product::{Error as ProductError, Product, build::Phase},
    scheduler::{Control, State},
};
use axiom_infrastructure::inspection::Consent;

struct PausingReviewer<'a> {
    db: &'a SqliteJournal,
    product: Product,
    reviewer: Reviewer,
}

impl ReviewThreads for PausingReviewer<'_> {
    fn review_route(&self, job: &Job) -> Option<axiom_engine::clarification::Profile> {
        self.reviewer.review_route(job)
    }
    async fn preflight(&self, job: &Job) -> Result<Provider, ProviderError> {
        let schedule = self
            .db
            .schedule(job.packet.candidate.run, &provider())
            .await
            .unwrap()
            .unwrap();
        self.db
            .pause_product(&self.product, Some(&schedule))
            .await
            .unwrap();
        self.reviewer.preflight(job).await
    }
    async fn launch(&self, job: &Job, p: &Provider) -> Result<Binding, feature::LaunchError> {
        self.reviewer.launch(job, p).await
    }
    async fn inspect(
        &self,
        _: &Job,
        _: Option<&Binding>,
    ) -> Result<(Binding, ReviewResult), ProviderError> {
        panic!("no review can be in flight")
    }
}

#[tokio::test]
async fn product_pause_during_review_preflight_revokes_the_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    writer(&root.join("profile"), &db, VERSION, true).await;
    let reviewing = working.transition(|b| b.phase = Phase::Reviewing).unwrap();
    db.save_product(&reviewing).await.unwrap();
    let consent = Consent {
        request: RequestId::new(),
        limits: db.review_limits(run).await.unwrap(),
        sequence: db
            .schedule(run, &provider())
            .await
            .unwrap()
            .unwrap()
            .sequence,
        revision: None,
    };
    let reviewer = PausingReviewer {
        db: &db,
        product: reviewing.clone(),
        reviewer: Reviewer::reporting("clean"),
    };
    assert_eq!(
        db.start_guarded_review(run, &reviewer, Some(reviewing.sequence), consent)
            .await,
        Err(feature::Error::Stale)
    );
    assert_eq!(reviewer.reviewer.starts.get(), 0);
    assert!(db.review(run).await.unwrap().is_none());
    assert_eq!(
        db.product(p.project)
            .await
            .unwrap()
            .execution()
            .unwrap()
            .phase,
        Phase::Paused
    );
}

#[tokio::test]
async fn product_resume_never_undoes_a_fresher_pipeline_pause_or_catalog_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    let schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
    db.pause_product(&working, Some(&schedule)).await.unwrap();
    let paused = db.product(p.project).await.unwrap();
    let old = db.schedule(run, &provider()).await.unwrap().unwrap();
    let next = paused.transition(|b| b.phase = Phase::Working).unwrap();
    db.control(RequestId::new(), &old, Control::Resume)
        .await
        .unwrap();
    db.control(
        RequestId::new(),
        &db.schedule(run, &provider()).await.unwrap().unwrap(),
        Control::Pause,
    )
    .await
    .unwrap();
    assert_eq!(
        db.resume_product(&next, Some(&old)).await,
        Err(ProductError::Stale)
    );
    assert_eq!(db.product(p.project).await.unwrap(), paused);
    let now = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert_eq!(now.state, State::Paused);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let catalog = db.catalog().await.unwrap();
    let mut registration = p.registration().unwrap();
    registration.checks = vec!["new-check".into()];
    let change = Change::Update(
        p.project,
        p.execution().unwrap().repository.unwrap(),
        registration,
    );
    assert!(
        db.register_product(catalog.revision, change, &p)
            .await
            .is_err()
    );
    assert_eq!(db.catalog().await.unwrap().revision, catalog.revision);
    db.resume_product(&next, Some(&now)).await.unwrap();
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap().state,
        State::Running
    );
}

#[tokio::test]
async fn product_unperformed_checkpoint_restores_evidence_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    writer(&root.join("profile"), &db, VERSION, true).await;
    let reviewing = working.transition(|b| b.phase = Phase::Reviewing).unwrap();
    db.save_product(&reviewing).await.unwrap();
    let reviewer = Reviewer::reporting("clean");
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
    let pending = db.reserve_checkpoint(&reviewing).await.unwrap();
    assert!(db.recovery_evidence().await.unwrap().is_empty());
    let paused = pending
        .transition(|b| {
            b.pending = None;
            b.phase = Phase::Paused;
        })
        .unwrap();
    db.save_product(&paused).await.unwrap();
    assert_eq!(db.recovery_evidence().await.unwrap()[0].0, run);
}

#[tokio::test]
async fn product_cancel_releases_only_a_settled_run_on_explicit_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    let before = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert_eq!(
        db.release_cancelled_product(&working, &before).await,
        Err(ProductError::Denied)
    );
    db.control(RequestId::new(), &before, Control::Cancel)
        .await
        .unwrap();
    let cancelled = db.schedule(run, &provider()).await.unwrap().unwrap();
    db.release_cancelled_product(&working, &cancelled)
        .await
        .unwrap();
    let restored = db.product(p.project).await.unwrap();
    let build = restored.execution().unwrap();
    assert!(build.editable());
    assert_eq!(build.phase, Phase::Paused);
    assert_eq!(build.base, p.execution().unwrap().base);
    assert_eq!(restored.next(), p.next());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        db.schedule(run, &provider()).await.unwrap().unwrap().state,
        State::Cancelled
    );
}

#[tokio::test]
async fn product_profile_pause_denies_new_filesystem_effects() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    db.pause_engine(db.engine_control().await.unwrap().0, true)
        .await
        .unwrap();
    for phase in [Phase::Initializing, Phase::Packaging] {
        let intent = p.transition(|b| b.phase = phase).unwrap();
        assert_eq!(db.save_product(&intent).await, Err(ProductError::Denied));
        assert_eq!(db.product(p.project).await.unwrap(), p);
    }
}

#[tokio::test]
async fn product_finished_under_pipeline_pause_requires_explicit_review_resume() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    let threads = Threads::new(Some(CONTRACT), None);
    let trees = axiom_infrastructure::worktree_root(&root.join("profile"))
        .await
        .unwrap();
    assert_eq!(
        drive(&db, &launch, &threads, Step::Start(&trees)).await,
        Ok(Observation::Running)
    );
    let active = db.schedule(run, &provider()).await.unwrap().unwrap();
    db.control(RequestId::new(), &active, Control::Pause)
        .await
        .unwrap();
    finish(&db, &launch, &threads).await;
    let finished = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert!(finished.finished_while_paused());
    db.pause_product(&working, Some(&finished)).await.unwrap();
    let paused = db.product(p.project).await.unwrap();
    assert_eq!(paused.execution().unwrap().phase, Phase::Paused);
    assert!(db.review(run).await.unwrap().is_none());
    let reviewing = paused.transition(|b| b.phase = Phase::Reviewing).unwrap();
    assert!(db.resume_product(&reviewing, Some(&active)).await.is_err());
    db.resume_product(&reviewing, Some(&finished))
        .await
        .unwrap();
    let reviewer = Reviewer::reporting("clean");
    let consent = Consent {
        request: RequestId::new(),
        limits: db.review_limits(run).await.unwrap(),
        sequence: finished.sequence,
        revision: None,
    };
    db.start_guarded_review(run, &reviewer, Some(reviewing.sequence), consent)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reviewer.starts.get(), 1);
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
}

#[tokio::test]
async fn product_cancel_after_failure_preserves_the_original_retry_budget() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = product::ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    writer(&root.join("profile"), &db, "invalid version", false).await;
    let failed = db.schedule(run, &provider()).await.unwrap().unwrap();
    let attempts = failed.tasks[0].attempts;
    assert_eq!(attempts, 1);
    db.control(RequestId::new(), &failed, Control::Cancel)
        .await
        .unwrap();
    let cancelled = db.schedule(run, &provider()).await.unwrap().unwrap();
    db.release_cancelled_product(&working, &cancelled)
        .await
        .unwrap();
    let restored = db.product(p.project).await.unwrap();
    assert_eq!(restored.execution().unwrap().active, Some(run));
    let held = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert_eq!(held.state, State::Paused);
    assert_eq!(held.tasks, failed.tasks);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.control(
        RequestId::new(),
        &held,
        Control::Retry(held.tasks[0].id.clone()),
    )
    .await
    .unwrap();
    let retry = db.schedule(run, &provider()).await.unwrap().unwrap();
    assert_eq!(retry.tasks[0].attempts, attempts);
    assert_eq!(retry.state, State::Paused);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}
