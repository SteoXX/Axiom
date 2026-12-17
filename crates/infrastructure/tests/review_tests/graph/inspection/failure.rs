use super::*;
use axiom_engine::{
    quality::Resolution as BudgetAnswer, scheduler::Error as ScheduleError, settings::Limit,
};

#[tokio::test]
async fn failed_final_correction_stops_its_repair_budget_once_across_restart() {
    for limit in [Limit::RepairCycles, Limit::Attempts] {
        let dir = tempfile::tempdir().unwrap();
        let (db, run, _) = ready(dir.path()).await;
        let reviewer = Reviewer::reporting(VERSION);
        db.start_review(run, &reviewer).await.unwrap();
        let review = db.inspect_review(run, &reviewer).await.unwrap();
        let project = review.candidate().input.project;
        super::super::super::scheduler::set(&db, project, Layer::Ceilings, &[(limit, 1)]).await;
        let batch = db.repair_review(run, review.revision).await.unwrap();
        let budget = db.repair_budget(run).await.unwrap();
        let failed = writer(dir.path(), &db, "broken", false).await;
        assert!(failed.path.exists());
        db.close().await;

        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let stopped = db.review(run).await.unwrap().unwrap();
        assert_eq!(stopped.stage, Stage::Exhausted);
        assert_eq!(stopped.revision, batch.revision + 1);
        assert_eq!(stopped.cycle, 1);
        let key = review.findings[0].key.clone();
        assert_eq!(stopped.stopped, [key].into());
        let inbox = db.budget_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 1);
        let stop = &inbox[0].stop;
        assert_eq!((stop.limit, stop.maximum, stop.used), (limit, 1, 1));
        assert_eq!(stop.problems, stopped.stopped);
        assert_eq!(stop.task, None);
        let schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
        let fix = schedule.tasks.last().unwrap();
        assert_eq!(fix.state, TaskState::Failed);
        assert_eq!(
            db.observe(fix.operation.unwrap(), Observation::Failed)
                .await,
            Err(ScheduleError::Stale)
        );
        assert_eq!(db.budget_inbox(None).await.unwrap(), inbox);
        db.answer_budget(RequestId::new(), stop, BudgetAnswer::Manual)
            .await
            .unwrap();
        super::super::super::scheduler::set(&db, project, Layer::Ceilings, &[]).await;
        assert_eq!(
            db.control(RequestId::new(), &schedule, Control::Retry(fix.id.clone()))
                .await,
            Err(ScheduleError::Limit)
        );
        assert!(db.repair_review(run, stopped.revision).await.is_err());
        assert!(db.start_review(run, &reviewer).await.is_err());
        assert_eq!(reviewer.starts.get(), 1);
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        assert!(db.budget_inbox(None).await.unwrap().is_empty());
        assert_eq!(db.repair_budget(run).await.unwrap(), budget);
        assert_eq!(db.review(run).await.unwrap().unwrap(), stopped);
    }
}

#[tokio::test]
async fn failed_schedule_write_rolls_back_the_review_and_stop_under_a_new_cap() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let reviewer = Reviewer::reporting(VERSION);
    db.start_review(run, &reviewer).await.unwrap();
    let review = db.inspect_review(run, &reviewer).await.unwrap();
    let batch = db.repair_review(run, review.revision).await.unwrap();
    let grant = db.reserve(&provider()).await.unwrap().unwrap();
    let operation = grant.lease.operation;
    super::super::super::scheduler::set(
        &db,
        review.candidate().input.project,
        Layer::Ceilings,
        &[(Limit::RepairCycles, 1)],
    )
    .await;
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER reject_failure BEFORE INSERT ON schedules
                 BEGIN SELECT RAISE(FAIL, 'test write failure'); END",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        db.recover_prelaunch(RequestId::new(), operation).await,
        Err(ScheduleError::Storage)
    );
    assert_eq!(db.review(run).await.unwrap().unwrap(), batch);
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert_eq!(db.active().await.unwrap()[0].lease.operation, operation);
    sqlx::query("DROP TRIGGER reject_failure")
        .execute(&mut connection)
        .await
        .unwrap();
    assert!(
        db.recover_prelaunch(RequestId::new(), operation)
            .await
            .unwrap()
    );
    assert_eq!(
        db.review(run).await.unwrap().unwrap().stage,
        Stage::Exhausted
    );
    assert!(db.active().await.unwrap().is_empty());
    assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
}
