//! Stress the actual review reservation, restart and delivery predicate. Only
//! provider responses are simulated. The Git objects and check receipts are real.
use super::*;

pub(super) enum Fault {
    Partial,
    LongFinding,
    Consumer,
    Changed(PathBuf),
    NeverCall,
}

pub(super) struct ProbeReview(pub(super) Reviewer, pub(super) Fault);

impl ReviewThreads for ProbeReview {
    fn review_route(&self, job: &Job) -> Option<axiom_engine::clarification::Profile> {
        self.0.review_route(job)
    }
    async fn preflight(&self, job: &Job) -> Result<Provider, ProviderError> {
        match &self.1 {
            Fault::NeverCall => panic!("unsupported packet reached provider preflight"),
            Fault::Changed(path) => fs::write(path, "external change").unwrap(),
            _ => {}
        }
        self.0.preflight(job).await
    }
    async fn launch(&self, job: &Job, p: &Provider) -> Result<Binding, feature::LaunchError> {
        self.0.launch(job, p).await
    }
    async fn inspect(
        &self,
        job: &Job,
        saved: Option<&Binding>,
    ) -> Result<(Binding, ReviewResult), ProviderError> {
        let (binding, ReviewResult::Completed(mut r)) = self.0.inspect(job, saved).await? else {
            unreachable!()
        };
        match &self.1 {
            Fault::Partial => r.coverage.as_mut().unwrap().files.clear(),
            Fault::LongFinding => r.findings[0].description = "è".repeat(2000),
            Fault::Consumer => {
                r.findings[0].repository = job.packet.candidate.input.repositories[1].id;
                r.findings[0].description = "x".repeat(2770);
            }
            _ => unreachable!(),
        }
        Ok((binding, ReviewResult::Completed(r)))
    }
}

#[tokio::test]
async fn incomplete_coverage_stays_blocked_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let cli = ProbeReview(Reviewer::reporting("clean"), Fault::Partial);
    let original = db.start_review(run, &cli).await.unwrap().unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let failed = db.inspect_review(run, &cli).await.unwrap();
    assert_eq!(failed.job, original.job);
    assert_eq!(failed.stage, Stage::Failed);
    assert!(!failed.clear());
    assert!(failed.report.is_none());
    assert!(
        db.delivery_candidates(run).await.unwrap()[0]
            .block
            .is_some()
    );
    assert!(db.start_review(run, &cli).await.is_err());
    assert_eq!(cli.0.starts.get(), 1);
}

#[tokio::test]
async fn oversized_fix_keeps_the_whole_finding_without_a_charge() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let cli = ProbeReview(Reviewer::reporting(VERSION), Fault::LongFinding);
    db.start_review(run, &cli).await.unwrap();
    let assessed = db.inspect_review(run, &cli).await.unwrap();
    assert_eq!(assessed.findings[0].description.len(), 4000);
    let before = db.repair_budget(run).await.unwrap();
    assert!(matches!(
        db.repair_review(run, assessed.revision).await,
        Err(feature::Error::RepairTooLarge)
    ));
    assert_eq!(before, db.repair_budget(run).await.unwrap());
    assert_eq!(db.review(run).await.unwrap(), Some(assessed));
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn changed_checkout_at_preflight_prevents_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, original) = ready(dir.path()).await;
    let cli = ProbeReview(
        Reviewer::reporting("clean"),
        Fault::Changed(original.path.join(CONTRACT)),
    );
    assert_eq!(db.start_review(run, &cli).await, Err(feature::Error::Stale));
    assert_eq!(cli.0.starts.get(), 0);
    assert!(db.review(run).await.unwrap().is_none());
}

#[tokio::test]
async fn unsupported_and_oversized_git_patches_do_not_reserve_or_probe() {
    for (body, error) in [
        (
            format!("{VERSION}\0binary"),
            feature::Error::UnsupportedPatch,
        ),
        (
            format!("{VERSION}\n{}", "z".repeat(128 * 1024)),
            feature::Error::ReviewTooLarge,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (db, run, original) = ready_with(dir.path(), &body, Overrides::default(), None).await;
        let cli = ProbeReview(Reviewer::reporting("clean"), Fault::NeverCall);
        assert_eq!(db.start_review(run, &cli).await, Err(error));
        assert_eq!(cli.0.starts.get(), 0);
        assert!(db.review(run).await.unwrap().is_none());
        assert_eq!(
            fs::read_to_string(original.path.join(CONTRACT)).unwrap(),
            body
        );
    }
}

#[tokio::test]
async fn patch_cap_releases_the_completed_writer_and_keeps_its_branch() {
    let dir = tempfile::tempdir().unwrap();
    let (db, approved, _, _) = enqueue(dir.path()).await;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let grant = reserve(&db, "contract").await;
    let worker = Threads::new(Some(CONTRACT), None);
    drive(&db, &grant, &worker, Step::Start(&root))
        .await
        .unwrap();
    let run = db.worker_run(grant.lease.operation).await.unwrap().unwrap();
    let content = "x".repeat(1024 * 1024);
    fs::write(run.path.join(CONTRACT), &content).unwrap();
    worker.completed.set(true);
    assert_eq!(
        drive(&db, &grant, &worker, Step::Inspect).await,
        Err(feature::Error::PatchTooLarge)
    );
    assert_eq!(
        fs::read_to_string(run.path.join(CONTRACT)).unwrap(),
        content
    );
    assert_ne!(git(&run.path, &["rev-parse", "HEAD"]), run.base);
    assert_eq!(view(&db, &approved).await.tasks[0].state, TaskState::Failed);
    assert!(db.review(approved.input.run).await.unwrap().is_none());
    assert_eq!(worker.starts.get(), 1);
}

#[tokio::test]
async fn oversized_composed_worker_context_blocks_both_approvals_until_edited() {
    let dir = tempfile::tempdir().unwrap();
    let (p, project, req) = setup(dir.path()).await;
    let db = &p.journal;
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = p
        .request(&project, req, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut worker = task(&g, "worker", &[]);
    worker.objective = "è".repeat(1940);
    let g = propose(&p, &g, vec![worker.clone()], &[]).await;
    assert_eq!(
        g.plan().unwrap().disposition,
        axiom_engine::planning::review::Disposition::Awaiting
    );
    assert_eq!(
        edit(db, &g, Edit::Approve).await,
        Err(Error::Invalid(Invalid::WorkerContext(worker.id.clone())))
    );
    assert!(
        db.enqueue_local(RequestId::new(), &g, Default::default(), false)
            .await
            .is_err()
    );
    worker.objective = "Small, bounded change".into();
    let resized = edit(db, &g, Edit::Replace(worker)).await.unwrap();
    let approved = edit(db, &resized, Edit::Approve).await.unwrap();
    assert_eq!(
        approved.plan().unwrap().disposition,
        axiom_engine::planning::review::Disposition::Approved
    );
    assert_eq!(p.threads.launches.get(), 1);
}

#[tokio::test]
async fn cross_repository_repair_counts_the_full_checkout_before_charging() {
    use axiom_engine::scheduler::Extension;
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("è".repeat(32));
    fs::create_dir(&profile).unwrap();
    let (db, run) = publication::two_repositories(&profile).await;
    let cli = ProbeReview(Reviewer::reporting("filter-v1 consumer"), Fault::Consumer);
    db.start_review(run, &cli).await.unwrap().unwrap();
    let assessed = db.inspect_review(run, &cli).await.unwrap();
    let mut schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
    let mut g = db.generation(run).await.unwrap().unwrap();
    let charged = axiom_engine::quality::RepairBudget {
        cycles: 1,
        attempts: assessed
            .findings
            .iter()
            .map(|f| (f.key.clone(), 1))
            .collect(),
    };
    let batch = Extension::repair(
        &schedule,
        &g,
        &assessed.findings,
        axiom_engine::scheduler::RepairEvidence {
            candidate: assessed.candidate(),
            report: assessed.report.as_ref().unwrap(),
            charged: &charged,
        },
    )
    .unwrap();
    // With only the filename and full hash this would have been accepted.
    batch
        .enqueue(&mut schedule, &mut g, Some(Path::new("")))
        .unwrap();
    let before = db.repair_budget(run).await.unwrap();
    assert!(matches!(
        db.repair_review(run, assessed.revision).await,
        Err(feature::Error::RepairTooLarge)
    ));
    assert_eq!(before, db.repair_budget(run).await.unwrap());
    assert_eq!(db.review(run).await.unwrap(), Some(assessed));
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}
