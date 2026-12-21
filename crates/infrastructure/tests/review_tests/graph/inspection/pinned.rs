//! Historical branch checks cannot establish a pass on the composed revision.
use super::*;

pub(super) async fn check_only(db: &SqliteJournal, root: &Path) -> axiom_engine::parallel::Suite {
    let grant = db.reserve(&provider()).await.unwrap().unwrap();
    run_verifier(db, &grant, root).await
}

async fn run_verifier(
    db: &SqliteJournal,
    grant: &Launch,
    root: &Path,
) -> axiom_engine::parallel::Suite {
    assert_eq!(grant.task.role, Role::Verifier);
    let no_model = Threads::new(None, None);
    assert_eq!(
        drive(db, grant, &no_model, Step::Start(root)).await,
        Ok(Observation::Succeeded)
    );
    assert_eq!(no_model.starts.get(), 0);
    db.integration(grant.lease.operation)
        .await
        .unwrap()
        .unwrap()
        .suite
        .unwrap()
}

#[tokio::test]
async fn composed_checks_survive_restart_and_run_again_on_the_repaired_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (db, approved, _, _) = enqueue(dir.path()).await;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    let run = approved.input.run;
    let repo = approved.input.repositories[0].id;
    for (name, file) in [("contract", CONTRACT), ("backend", BACKEND), ("ui", UI)] {
        let grant = reserve(&db, name).await;
        let worker = Threads::new(Some(file), None);
        drive(&db, &grant, &worker, Step::Start(&root))
            .await
            .unwrap();
        let path = db
            .worker_run(grant.lease.operation)
            .await
            .unwrap()
            .unwrap()
            .path;
        // The combined 50-file change includes all three writers, a schema
        // migration, generated data and a lockfile. Nothing may be elided.
        match name {
            "contract" => fs::write(
                path.join("contract/schema.json"),
                r#"{"date":"controlled by contract/version"}"#,
            )
            .unwrap(),
            "backend" => {
                fs::write(
                    path.join("backend/001.sql"),
                    "ALTER TABLE events ADD COLUMN date TEXT;",
                )
                .unwrap();
                // Generate more than 32 KiB of check output in a real detached suite.
                fs::write(path.join(BACKEND), "filter-v1\n".repeat(2200)).unwrap();
            }
            _ => {
                fs::write(path.join("ui/package.lock"), "filter=1.0.0").unwrap();
                fs::write(
                    path.join("ui/client.js"),
                    "export const requiredContract = 'filter-v1 fixed';",
                )
                .unwrap();
            }
        }
        let count = if name == "contract" { 15 } else { 14 };
        for i in 0..count {
            let item = format!("{name}/generated_{i}.txt");
            fs::write(
                path.join(item),
                "Città di prova • generated data\n".repeat(30),
            )
            .unwrap();
        }
        finish(&db, &grant, &worker).await;
    }
    let composed = check_only(&db, &root).await;
    assert!(composed.evidence[0].output.contains("[…]"));
    let reviewer = Reviewer::reporting(VERSION);
    assert_eq!(db.start_review(run, &reviewer).await.unwrap(), None);
    assert_eq!(reviewer.starts.get(), 0);
    assert!(db.review(run).await.unwrap().is_none());
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    for _ in 0..3 {
        assert_eq!(check_only(&db, &root).await.vector, composed.vector);
    }
    // Lost launch receipt on a real two-parent merge. Reopening must
    // validate that exact object, without recomposing the siblings.
    let mut reviewer = reviewer;
    reviewer.lost = true;
    assert!(db.start_review(run, &reviewer).await.is_err());
    let original = db.review(run).await.unwrap().unwrap();
    assert_eq!(original.stage, Stage::Launching);
    let charged = db.repair_budget(run).await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(original.candidate().vector, composed.vector);
    assert_eq!(original.candidate().checks.len(), 5);
    let ctx = original.job.context.as_ref().unwrap();
    assert_eq!(ctx.files.len(), 50);
    eprintln!(
        "integrated: {} patch, {} input, {} echo",
        ctx.patch_bytes, ctx.input_bytes, ctx.echo_bytes
    );
    let prompt = original.job.prompt().unwrap();
    assert!(!prompt.contains("[…]"));
    for expected in [
        "schema.json",
        "001.sql",
        "package.lock",
        "client.js",
        "generated_14.txt",
    ] {
        assert!(prompt.contains(expected));
    }
    let assessed = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(assessed.job.id, original.job.id);
    assert_eq!(assessed.job.prompt().unwrap(), prompt);
    assert!(!assessed.clear());
    assert_eq!(assessed.findings[0].owner.to_string(), "contract");
    assert_eq!(assessed.findings[0].sha, composed.vector[&repo]);
    assert_eq!(reviewer.starts.get(), 1);
    assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    db.repair_review(run, assessed.revision).await.unwrap();

    let fix = writer(dir.path(), &db, "filter-v1 fixed", true).await;
    assert_eq!(fix.base, composed.vector[&repo].as_str());
    for _ in 0..3 {
        let checked = check_only(&db, &root).await;
        assert_eq!(checked.vector[&repo].as_str(), candidate(&fix));
    }
    let clean = Reviewer::reporting("clean");
    let result = db.start_review(run, &clean).await.unwrap().unwrap();
    assert_eq!(result.candidate().plan, *approved.plan().unwrap());
    assert_eq!(result.candidate().checks.len(), 5);
    assert_ne!(result.job.id, assessed.job.id);
    assert_ne!(result.job.prompt().unwrap(), prompt);
    assert!(!result.job.covers(assessed.report.as_ref().unwrap()));
    assert_eq!(result.job.context.as_ref().unwrap().files.len(), 50);
    assert!(
        result
            .candidate()
            .checks
            .iter()
            .all(|c| c.vector[&repo].as_str() == candidate(&fix))
    );
    assert!(db.inspect_review(run, &clean).await.unwrap().clear());
    assert_eq!((reviewer.starts.get(), clean.starts.get()), (1, 1));
}

#[tokio::test]
async fn optional_review_allows_composed_delivery_checks_without_a_reviewer() {
    use axiom_engine::delivery::publication::Block;
    use axiom_infrastructure::inspection::Consent;
    let dir = tempfile::tempdir().unwrap();
    let (db, g, _, _) = enqueue_with_review(dir.path(), false).await;
    assert!(db.reserve_delivery_check().await.unwrap().is_none());
    let run = g.input.run;
    let root = axiom_infrastructure::worktree_root(dir.path())
        .await
        .unwrap();
    for (name, file) in [("contract", CONTRACT), ("backend", BACKEND), ("ui", UI)] {
        let grant = reserve(&db, name).await;
        let worker = Threads::new(Some(file), None);
        drive(&db, &grant, &worker, Step::Start(&root))
            .await
            .unwrap();
        finish(&db, &grant, &worker).await;
    }
    let composed = check_only(&db, &root).await;
    let before = db.delivery_candidates(run).await.unwrap().remove(0);
    assert!(!before.review_required);
    assert_eq!(before.block, Some(Block::Checks));
    let consent = Consent {
        request: RequestId::new(),
        sequence: before.sequence,
        revision: None,
        limits: db.review_limits(run).await.unwrap(),
    };
    assert!(db.verify_delivery_at(run, consent).await.unwrap());
    assert!(db.verify_delivery_at(run, consent).await.is_err());
    // Simulate a known failed verifier. Its retry reuses the ordinary
    // scheduler and budget without invalidating any writer or starting AI.
    let failed = db.reserve_delivery_check().await.unwrap().unwrap();
    assert!(failed.instance().is_none());
    assert_eq!(failed.task.role, Role::Verifier);
    db.observe(failed.lease.operation, Observation::Failed)
        .await
        .unwrap();
    let snapshot = view(&db, &g).await;
    assert!(snapshot.standalone_check(&failed.task.id));
    use axiom_engine::settings::Limit::Attempts;
    assert!(db.exhausted_retries(&snapshot).await.unwrap().is_empty());
    scheduler::set(&db, g.input.project, Layer::Ceilings, &[(Attempts, 1)]).await;
    assert_eq!(
        db.exhausted_retries(&snapshot).await.unwrap(),
        std::collections::BTreeSet::from([failed.task.id.clone()])
    );
    scheduler::set(&db, g.input.project, Layer::Ceilings, &[(Attempts, 2)]).await;
    assert!(db.exhausted_retries(&snapshot).await.unwrap().is_empty());
    assert!(
        db.control(
            RequestId::new(),
            &snapshot,
            Control::Retry(g.plan().unwrap().tasks[0].id.clone())
        )
        .await
        .is_err()
    );
    db.control(
        RequestId::new(),
        &snapshot,
        Control::Retry(failed.task.id.clone()),
    )
    .await
    .unwrap();
    assert!(
        db.control(
            RequestId::new(),
            &snapshot,
            Control::Retry(failed.task.id.clone())
        )
        .await
        .is_err()
    );
    for _ in 0..3 {
        let grant = db.reserve_delivery_check().await.unwrap().unwrap();
        assert_eq!(
            run_verifier(&db, &grant, &root).await.vector,
            composed.vector
        );
    }
    let latest = view(&db, &g).await;
    let retried = latest
        .tasks
        .iter()
        .find(|t| t.id == failed.task.id)
        .unwrap();
    assert_eq!(retried.attempts, 2);
    assert_ne!(retried.operation, Some(failed.lease.operation));
    let after = db.delivery_candidates(run).await.unwrap().remove(0);
    assert_eq!(after.head, before.head);
    assert_eq!(after.block, None);
    assert!(
        !db.verify_delivery_at(
            run,
            Consent {
                request: RequestId::new(),
                sequence: after.sequence,
                limits: db.review_limits(run).await.unwrap(),
                ..consent
            }
        )
        .await
        .unwrap()
    );
    assert!(db.review(run).await.unwrap().is_none());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}
