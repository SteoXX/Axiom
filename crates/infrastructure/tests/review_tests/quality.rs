use super::{
    Layer, RequestId, SqliteJournal,
    scheduler::{graph, provider, set, view},
    setup,
};
use axiom_engine::{
    quality::Resolution,
    scheduler::{Control, Error as ScheduleError, Observation},
    settings::Limit::{Attempts, RepairCycles},
};

#[tokio::test]
async fn live_zero_cap_and_scheduler_failure_create_one_durable_stop() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["worker"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    set(
        db,
        a.id,
        Layer::Ceilings,
        &[(Attempts, 0), (RepairCycles, 0)],
    )
    .await;
    let first = db.reserve(&provider()).await.unwrap().unwrap();
    db.observe(first.lease.operation, Observation::Failed)
        .await
        .unwrap();
    let failed = view(db, &g).await;
    let retry = Control::Retry(first.task.id);
    assert_eq!(
        db.control(RequestId::new(), &failed, retry.clone()).await,
        Err(ScheduleError::Limit)
    );
    set(
        db,
        a.id,
        Layer::Ceilings,
        &[(Attempts, 4), (RepairCycles, 5)],
    )
    .await;
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        db.control(RequestId::new(), &failed, retry).await,
        Err(ScheduleError::Limit)
    );
    let decisions = db.budget_inbox(None).await.unwrap();
    assert_eq!(decisions.len(), 1);
    let entry = &decisions[0];
    assert_eq!(entry.project, a.id);
    assert_eq!(entry.project_name.as_ref(), Some(&a.name));
    assert_eq!(entry.stop.task.as_ref(), Some(&failed.tasks[0].id));
    assert!(entry.stop.problems.is_empty());
    db.answer_budget(RequestId::new(), &entry.stop, Resolution::Manual)
        .await
        .unwrap();
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn lowering_a_cap_after_retry_was_queued_cannot_cause_a_later_unattended_launch() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["worker"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let first = db.reserve(&provider()).await.unwrap().unwrap();
    db.observe(first.lease.operation, Observation::Failed)
        .await
        .unwrap();
    db.control(
        RequestId::new(),
        &view(db, &g).await,
        Control::Retry(first.task.id),
    )
    .await
    .unwrap();
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    set(db, a.id, Layer::Ceilings, &[(Attempts, 1)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    set(db, a.id, Layer::Ceilings, &[(Attempts, 2)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
    assert_eq!(view(db, &g).await.tasks[0].attempts, 1);
}
