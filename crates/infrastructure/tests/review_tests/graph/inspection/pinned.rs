//! Historical branch checks cannot establish a pass on the composed revision.
use super::*;

pub(super) async fn check_only(db: &SqliteJournal, root: &Path) -> axiom_engine::parallel::Suite {
    let grant = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(grant.task.role, Role::Verifier);
    let no_model = Threads::new(None, None);
    assert_eq!(
        drive(db, &grant, &no_model, Step::Start(root)).await,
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
        finish(&db, &grant, &worker).await;
    }
    let composed = check_only(&db, &root).await;
    let reviewer = Reviewer::reporting(VERSION);
    assert_eq!(db.start_review(run, &reviewer).await.unwrap(), None);
    assert_eq!(reviewer.starts.get(), 0);
    assert!(db.review(run).await.unwrap().is_none());
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    for _ in 0..3 {
        assert_eq!(check_only(&db, &root).await.vector, composed.vector);
    }
    let original = db.start_review(run, &reviewer).await.unwrap().unwrap();
    assert_eq!(original.candidate().vector, composed.vector);
    assert_eq!(original.candidate().checks.len(), 5);
    let assessed = db.inspect_review(run, &reviewer).await.unwrap();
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
