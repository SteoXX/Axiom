use super::{
    Layer, RequestId, SqliteJournal,
    scheduler::{graph, project, provider, set, view},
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
    let stopped = std::collections::BTreeSet::from([first.task.id.clone()]);
    assert_eq!(db.exhausted_retries(&failed).await.unwrap(), stopped);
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
    assert_eq!(db.exhausted_retries(&failed).await.unwrap(), stopped);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn retry_preview_tracks_live_caps_without_recording_a_stop() {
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
    let failed = view(db, &g).await;
    assert!(db.exhausted_retries(&failed).await.unwrap().is_empty());
    set(db, a.id, Layer::Ceilings, &[(Attempts, 1)]).await;
    assert!(
        db.exhausted_retries(&failed)
            .await
            .unwrap()
            .contains(&first.task.id)
    );
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    set(db, a.id, Layer::Ceilings, &[(Attempts, 2)]).await;
    assert!(db.exhausted_retries(&failed).await.unwrap().is_empty());
    db.control(RequestId::new(), &failed, Control::Retry(first.task.id))
        .await
        .unwrap();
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

#[tokio::test]
async fn tightening_then_relaxing_without_dispatch_retires_even_a_paused_retry() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["later"]).await;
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
    db.control(RequestId::new(), &view(db, &g).await, Control::Pause)
        .await
        .unwrap();
    set(db, a.id, Layer::NextRun, &[(Attempts, 0)]).await;
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    set(db, a.id, Layer::Project, &[(Attempts, 1)]).await;
    set(db, a.id, Layer::Project, &[(Attempts, 2)]).await;
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    db.control(RequestId::new(), &view(&db, &g).await, Control::Resume)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.budget_inbox(Some(a.id)).await.unwrap().len(), 1);
    assert_eq!(view(&db, &g).await.tasks[0].attempts, 1);
}

#[tokio::test]
async fn an_earlier_project_grant_cannot_hide_a_later_exhausted_retry() {
    check_exhausted_retry(false).await;
}

#[tokio::test]
async fn v13_upgrade_retires_capped_retry_before_initial_relaxation() {
    check_exhausted_retry(true).await;
}

async fn check_exhausted_retry(upgrade: bool) {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Later project").await;
    let ga = graph(&p, &a, &request, &["eligible"]).await;
    let gb = graph(&p, &b, &request, &["retry"]).await;
    db.enqueue(RequestId::new(), &gb, Default::default(), false)
        .await
        .unwrap();
    let first = db.reserve(&provider()).await.unwrap().unwrap();
    db.observe(first.lease.operation, Observation::Failed)
        .await
        .unwrap();
    db.control(
        RequestId::new(),
        &view(db, &gb).await,
        Control::Retry(first.task.id),
    )
    .await
    .unwrap();
    db.enqueue(RequestId::new(), &ga, Default::default(), false)
        .await
        .unwrap();
    p.journal.close().await;
    // Simulate a profile tightened before settings writes retired retries.
    let options = SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
    let mut previous = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::query("INSERT INTO preferences(scope,owner,overrides) VALUES('ceilings','',?)")
        .bind(r#"{"limits":{"Attempts":1},"flags":{},"autonomy":null}"#)
        .execute(&mut previous)
        .await
        .unwrap();
    if upgrade {
        sqlx::raw_sql(
            "DROP VIEW active_budget_decisions; DROP TABLE repair_verifications;
             DROP TABLE repair_events; DROP TABLE budget_answers; DROP TABLE budget_decisions;
             PRAGMA user_version=13",
        )
        .execute(&mut previous)
        .await
        .unwrap();
    }
    previous.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    if upgrade {
        set(&db, a.id, Layer::Ceilings, &[(Attempts, 2)]).await;
    }
    let other = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(other.task.project, a.id);
    let stops = db.budget_inbox(Some(b.id)).await.unwrap();
    assert_eq!(stops.len(), 1);
    if !upgrade {
        set(&db, a.id, Layer::Ceilings, &[(Attempts, 2)]).await;
    }
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(view(&db, &gb).await.tasks[0].attempts, 1);
    assert_eq!(db.budget_inbox(Some(b.id)).await.unwrap(), stops);
}
