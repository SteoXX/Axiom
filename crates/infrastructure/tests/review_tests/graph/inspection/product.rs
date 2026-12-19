//! Real bootstrap, scheduler, checks, review journal and Git effects.
//! Only worker edits and the independent review reply are scripted.
use super::*;
use axiom_engine::product::{
    Action, Brief, Error as ProductError, Field, Increment, IncrementId, Product, Proposal,
    build::{Build, Phase as BuildPhase},
};
use axiom_infrastructure::bootstrap;

fn roadmap() -> Proposal {
    let increment = |name: &str, file: &str, command: &str, depends: Vec<IncrementId>| Increment {
        id: name.into(),
        milestone: name.into(),
        title: format!("Add {name}"),
        objective: format!("Expose {VERSION} in {file}"),
        criteria: vec![format!("{file} reports {VERSION}")],
        depends,
        fields: vec![Field::Idea],
        scope: vec![file.into()],
        checks: vec![command.into()],
    };
    Proposal {
        specification: "Expose the current version to clients".into(),
        architecture: "Static version files".into(),
        stack: "Plain text".into(),
        rationale: "Offline compatibility".into(),
        alternatives: "HTTP endpoint".into(),
        tradeoffs: "No live refresh".into(),
        assumptions: "Single version".into(),
        exclusions: "Authentication".into(),
        testing: "Verify each artifact".into(),
        completion: "Both files agree".into(),
        risks: "Version drift".into(),
        open: String::new(),
        increments: vec![
            increment("contract", CONTRACT, CONTRACT_CHECK, vec![]),
            increment("backend", BACKEND, BACKEND_CHECK, vec!["contract".into()]),
        ],
        run: "Read backend/reply".into(),
    }
}

pub(super) async fn ready_product(dir: &Path) -> (SqliteJournal, Product) {
    let profile = dir.join("profile");
    let source = dir.join("Product città");
    fs::create_dir(&source).unwrap();
    let db = SqliteJournal::open(&profile).await.unwrap();
    let project = db
        .change_catalog(0, Change::Create("Product".into(), Some(input().project)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let mut p = db.product(project).await.unwrap();
    for action in [
        Action::Save(Brief {
            fields: [(Field::Idea, "Publish a version".into())].into(),
            visual: false,
        }),
        Action::Edit(roadmap()),
        Action::Approve,
    ] {
        p = p.apply(action).unwrap();
        db.save_product(&p).await.unwrap();
    }
    let settings = db.settings(project).await.unwrap().effective().unwrap();
    let build = Build::new(source.clone(), true, settings);
    let operation = build.operation;
    p = p.start_build(build).unwrap();
    db.save_product(&p).await.unwrap();
    let base = bootstrap::init(&source, &profile, operation, &p.instructions().unwrap())
        .await
        .unwrap();
    let catalog = db
        .change_catalog(1, Change::Attach(project, p.registration().unwrap()))
        .await
        .unwrap();
    let repository = catalog.projects[0].repositories[0].id;
    p = p
        .transition(|b| {
            b.repository = Some(repository);
            b.base = Some(base);
            b.phase = BuildPhase::Ready;
        })
        .unwrap();
    db.save_product(&p).await.unwrap();
    (db, p)
}

async fn reviewed(db: &SqliteJournal, working: &Product, check: &str, head: &str) -> Product {
    let run = working.execution().unwrap().active.unwrap();
    let reviewing = working
        .transition(|b| b.phase = BuildPhase::Reviewing)
        .unwrap();
    db.save_product(&reviewing).await.unwrap();
    assert!(db.reserve_checkpoint(&reviewing).await.is_err());
    let reviewer = Reviewer::reporting("clean");
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    let reviewed = db.inspect_review(run, &reviewer).await.unwrap();
    assert!(reviewed.clear());
    assert_eq!(reviewer.starts.get(), 1);
    let candidate = reviewed.candidate();
    let repo = working.execution().unwrap().repository.unwrap();
    assert_eq!(candidate.vector[&repo].as_str(), head);
    assert!(
        candidate
            .checks
            .iter()
            .any(|c| c.check.command == check && c.vector == candidate.vector && c.exit == 0)
    );
    let pending = db.reserve_checkpoint(&reviewing).await.unwrap();
    let receipt = pending.execution().unwrap().pending.as_ref().unwrap();
    assert_eq!(receipt.head.as_str(), head);
    assert_eq!(receipt.run, run);
    assert_eq!(receipt.review, reviewed.revision);
    assert!(receipt.checks.iter().any(|c| c == check));
    pending
}

// Acknowledge only after the external receipt matches.
async fn acknowledge(db: &SqliteJournal, observed: &Product) -> Product {
    let b = observed.execution().unwrap();
    bootstrap::verify_owner(&b.directory, b.operation)
        .await
        .unwrap();
    bootstrap::verify(&b.directory, &b.pending.as_ref().unwrap().head)
        .await
        .unwrap();
    let paused = observed.acknowledge(false).unwrap();
    assert_eq!(paused.execution().unwrap().phase, BuildPhase::Paused);
    assert!(paused.acknowledge(false).is_err());
    db.save_product(&paused).await.unwrap();
    paused
}

#[tokio::test]
async fn product_reopens_after_fast_forward_and_queues_only_the_next_increment() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let profile = root.join("profile");
    let (db, p) = ready_product(&root).await;
    let first = db.enqueue_increment(&p, true).await.unwrap();
    assert_eq!(
        db.enqueue_increment(&p, true).await,
        Err(ProductError::Stale)
    );
    assert_eq!(db.generations(p.project).await.unwrap().len(), 1);
    let original = writer(&profile, &db, VERSION, true).await;
    let pending = reviewed(&db, &first, CONTRACT_CHECK, candidate(&original)).await;
    let b = pending.execution().unwrap();
    let receipt = b.pending.as_ref().unwrap();
    assert_eq!(receipt.increments, ["contract"]);
    bootstrap::advance(&b.directory, b.base.as_ref().unwrap(), &receipt.head)
        .await
        .unwrap();
    // Interrupt after Git advanced main and before SQLite acknowledged it.
    db.close().await;
    let db = SqliteJournal::open(&profile).await.unwrap();
    let observed = db.product(p.project).await.unwrap();
    assert_eq!(observed, pending);
    assert_eq!(
        db.enqueue_increment(&observed, true).await,
        Err(ProductError::Denied)
    );
    acknowledge(&db, &observed).await;
    db.close().await;
    let db = SqliteJournal::open(&profile).await.unwrap();
    let paused = db.product(p.project).await.unwrap();
    assert_eq!(paused.next().unwrap().id, "backend");
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let resumed = paused.transition(|b| b.phase = BuildPhase::Ready).unwrap();
    db.save_product(&resumed).await.unwrap();
    let second = db.enqueue_increment(&resumed, true).await.unwrap();
    assert_eq!(second.execution().unwrap().batch, ["backend"]);
    assert_ne!(second.execution().unwrap().active, Some(receipt.run));
    assert_eq!(db.generations(p.project).await.unwrap().len(), 2);
    let next = reserve(&db, "backend").await;
    let mut backend = Threads::new(Some(BACKEND), Some(candidate(&original)));
    let content = format!("{VERSION}\n{}", "generated product data è\n".repeat(2800));
    backend.value = &content;
    let trees = axiom_infrastructure::worktree_root(&profile).await.unwrap();
    assert_eq!(
        drive(&db, &next, &backend, Step::Start(&trees)).await,
        Ok(Observation::Running)
    );
    let change = finish(&db, &next, &backend).await;
    let verify = reserve(&db, "verify").await;
    let threads = Threads::new(None, None);
    assert_eq!(
        drive(&db, &verify, &threads, Step::Start(&trees)).await,
        Ok(Observation::Succeeded)
    );
    let final_intent = reviewed(&db, &second, BACKEND_CHECK, candidate(&change)).await;
    let checkpoint = final_intent.execution().unwrap().pending.as_ref().unwrap();
    let review = db.review(checkpoint.run).await.unwrap().unwrap();
    let ctx = review.job.context.as_ref().unwrap();
    assert!(ctx.input_bytes > 64 * 1024);
    assert_eq!(ctx.files.len(), 1);
    eprintln!(
        "single product file: {} patch, {} input, {} echo",
        ctx.patch_bytes, ctx.input_bytes, ctx.echo_bytes
    );
    assert_eq!(checkpoint.increments, ["backend"]);
    assert!(checkpoint.checks.iter().any(|c| c == CONTRACT_CHECK));
    let b = final_intent.execution().unwrap();
    bootstrap::advance(&b.directory, b.base.as_ref().unwrap(), &checkpoint.head)
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(b.directory.join(BACKEND)).unwrap(),
        content
    );
    let sealed = acknowledge(&db, &final_intent).await;
    assert!(sealed.next().is_none());
    assert!(sealed.ready_to_package());
    assert!(!paused.ready_to_package());
    assert_eq!(sealed.execution().unwrap().checkpoints.len(), 2);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let package = profile.join("release.zip");
    bootstrap::package(&b.directory, &checkpoint.head, &package)
        .await
        .unwrap();
    bootstrap::inspect_package(&b.directory, &checkpoint.head, &package)
        .await
        .unwrap();
}

#[tokio::test]
async fn product_failed_worker_check_never_advances_the_bootstrap_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let profile = root.join("profile");
    let (db, p) = ready_product(&root).await;
    let first = db.enqueue_increment(&p, true).await.unwrap();
    let worker = writer(&profile, &db, "wrong version", false).await;
    let implementation = worker.implementation.as_ref().unwrap();
    assert_eq!(implementation.evidence.as_ref().unwrap().exit, Some(1));
    let build = first.execution().unwrap();
    assert!(db.reserve_checkpoint(&first).await.is_err());
    assert!(db.review(build.active.unwrap()).await.unwrap().is_none());
    db.close().await;
    let db = SqliteJournal::open(&profile).await.unwrap();
    let restored = db.product(p.project).await.unwrap();
    assert_eq!(restored, first);
    assert!(build.checkpoints.is_empty() && build.pending.is_none());
    assert_eq!(restored.next().unwrap().id, "contract");
    bootstrap::verify(&build.directory, build.base.as_ref().unwrap())
        .await
        .unwrap();
    assert!(!build.directory.join(CONTRACT).exists());
}

#[tokio::test]
async fn product_pause_and_scheduler_control_commit_together() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let (db, p) = ready_product(&root).await;
    let working = db.enqueue_increment(&p, true).await.unwrap();
    let run = working.execution().unwrap().active.unwrap();
    let schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
    let mut stale = schedule.clone();
    stale.sequence += 1;
    assert_eq!(
        db.pause_product(&working, Some(&stale)).await,
        Err(ProductError::Stale)
    );
    assert_eq!(db.product(p.project).await.unwrap(), working);
    db.pause_product(&working, Some(&schedule)).await.unwrap();
    let paused = db.product(p.project).await.unwrap();
    assert_eq!(paused.execution().unwrap().phase, BuildPhase::Paused);
    assert!(!paused.execution().unwrap().automatic);
    assert_eq!(paused.execution().unwrap().active, Some(run));
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        db.pause_product(&working, Some(&schedule)).await,
        Err(ProductError::Stale)
    );
}

// Both independent checks are required on the same integrated candidate.
struct BatchReviewer(Reviewer);

impl ReviewThreads for BatchReviewer {
    fn review_route(&self, job: &Job) -> Option<axiom_engine::clarification::Profile> {
        self.0.review_route(job)
    }
    async fn preflight(&self, job: &Job) -> Result<Provider, ProviderError> {
        assert!(job.prompt().unwrap().contains(BACKEND_CHECK));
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
        let (binding, ReviewResult::Completed(mut report)) = self.0.inspect(job, saved).await?
        else {
            unreachable!()
        };
        report.criteria.push(Decision {
            criterion: 2,
            met: true,
            evidence: BACKEND_CHECK.into(),
        });
        Ok((binding, ReviewResult::Completed(report)))
    }
}

#[tokio::test]
async fn product_revises_one_disjoint_writer_without_replaying_its_retired_check() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let profile = root.join("profile");
    let (db, p) = ready_product(&root).await;
    let mut plan = roadmap();
    plan.increments[1].milestone = "contract".into();
    plan.increments[1].depends.clear();
    plan.increments[1].fields = vec![Field::Features];
    let mut p = p;
    for action in [Action::Edit(plan.clone()), Action::Approve] {
        p = p.apply(action).unwrap();
        db.save_product(&p).await.unwrap();
    }
    p = p.transition(|b| b.phase = BuildPhase::Ready).unwrap();
    db.save_product(&p).await.unwrap();
    let working = db.enqueue_increment(&p, true).await.unwrap();
    assert_eq!(working.execution().unwrap().batch, ["contract", "backend"]);
    let run = working.execution().unwrap().active.unwrap();
    let trees = axiom_infrastructure::worktree_root(&profile).await.unwrap();
    let contract = reserve(&db, "contract").await;
    let backend = reserve(&db, "backend").await;
    for (launch, file) in [(&contract, CONTRACT), (&backend, BACKEND)] {
        let threads = Threads::new(Some(file), None);
        assert_eq!(
            drive(&db, launch, &threads, Step::Start(&trees)).await,
            Ok(Observation::Running)
        );
        finish(&db, launch, &threads).await;
    }
    let verifier = reserve(&db, "verify").await;
    assert_eq!(
        drive(
            &db,
            &verifier,
            &Threads::new(None, None),
            Step::Start(&trees)
        )
        .await,
        Ok(Observation::Succeeded)
    );
    let reviewing = working
        .transition(|b| b.phase = BuildPhase::Reviewing)
        .unwrap();
    db.save_product(&reviewing).await.unwrap();
    let reviewer = BatchReviewer(Reviewer::reporting("clean"));
    // The branch receipts precede composition. The first request schedules
    // both writer checks on the combined head before spending a review turn.
    assert_eq!(db.start_review(run, &reviewer).await.unwrap(), None);
    assert_eq!(reviewer.0.starts.get(), 0);
    let first = pinned::check_only(&db, &trees).await;
    assert_eq!(first.vector, pinned::check_only(&db, &trees).await.vector);
    db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());
    let pending = db.reserve_checkpoint(&reviewing).await.unwrap();
    let b = pending.execution().unwrap();
    let receipt = b.pending.as_ref().unwrap();
    assert_eq!(receipt.checks.len(), 2);
    bootstrap::advance(&b.directory, b.base.as_ref().unwrap(), &receipt.head)
        .await
        .unwrap();
    let sealed = acknowledge(&db, &pending).await;

    let mut brief = sealed.brief.clone();
    let requirement = "Add an offline fallback to the backend";
    brief.fields.insert(Field::Features, requirement.into());
    let mut revised = sealed.apply(Action::Save(brief)).unwrap();
    db.save_product(&revised).await.unwrap();
    assert_eq!(
        revised.execution().unwrap().checkpoints[0].increments,
        ["contract"]
    );
    assert_eq!(
        revised.execution().unwrap().base.as_ref(),
        Some(&receipt.head)
    );
    let replacement = "git grep -l -F fallback -- backend/reply";
    plan.increments[1].checks = vec![replacement.into()];
    for action in [Action::Edit(plan), Action::Approve] {
        revised = revised.apply(action).unwrap();
        db.save_product(&revised).await.unwrap();
    }
    let catalog = db.catalog().await.unwrap();
    db.change_catalog(
        catalog.revision,
        Change::Update(
            revised.project,
            b.repository.unwrap(),
            revised.registration().unwrap(),
        ),
    )
    .await
    .unwrap();
    let resumed = revised.transition(|b| b.phase = BuildPhase::Ready).unwrap();
    db.save_product(&resumed).await.unwrap();
    let next = db.enqueue_increment(&resumed, true).await.unwrap();
    assert_eq!(next.execution().unwrap().batch, ["backend"]);
    let g = db
        .generation(next.execution().unwrap().active.unwrap())
        .await
        .unwrap()
        .unwrap();
    let tasks = &g.plan().unwrap().tasks;
    assert!(
        axiom_engine::execution::request(&g, &tasks[0])
            .unwrap()
            .brief
            .contains(requirement)
    );
    let commands: BTreeSet<_> = tasks
        .iter()
        .flat_map(|t| t.checks.iter().map(|c| c.command.as_str()))
        .collect();
    assert_eq!(commands, [replacement, CONTRACT_CHECK].into());
}
