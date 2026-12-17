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

#[tokio::test]
async fn failed_surviving_owner_gets_a_distinct_cycle_stop_after_an_answered_attempt_stop() {
    use super::super::super::scheduler::set;
    for queued in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (db, approved, _, _) = enqueue(dir.path()).await;
        let root = axiom_infrastructure::worktree_root(dir.path())
            .await
            .unwrap();
        let run = approved.input.run;
        let project = approved.input.project;
        for (name, file) in [("contract", CONTRACT), ("backend", BACKEND), ("ui", UI)] {
            let grant = reserve(&db, name).await;
            let worker = Threads::new(Some(file), None);
            drive(&db, &grant, &worker, Step::Start(&root))
                .await
                .unwrap();
            finish(&db, &grant, &worker).await;
        }
        pinned::check_only(&db, &root).await;
        let mut first = Reviewer::reporting(VERSION);
        first.path = UI;
        assert_eq!(db.start_review(run, &first).await.unwrap(), None);
        for _ in 0..3 {
            pinned::check_only(&db, &root).await;
        }
        db.start_review(run, &first).await.unwrap().unwrap();
        let review = db.inspect_review(run, &first).await.unwrap();
        let ui = review.findings[0].key.clone();
        db.repair_review(run, review.revision).await.unwrap();
        let grant = db.reserve(&provider()).await.unwrap().unwrap();
        let mut worker = Threads::new(Some(UI), None);
        worker.value = "filter-v1 first";
        drive(&db, &grant, &worker, Step::Start(&root))
            .await
            .unwrap();
        finish(&db, &grant, &worker).await;
        for _ in 0..3 {
            pinned::check_only(&db, &root).await;
        }

        let mut second = Reviewer::reporting("filter-v1 first");
        second.path = UI;
        second.backend = true;
        db.start_review(run, &second).await.unwrap().unwrap();
        let review = db.inspect_review(run, &second).await.unwrap();
        let backend = review
            .findings
            .iter()
            .find(|f| f.path == BACKEND)
            .unwrap()
            .key
            .clone();
        db.repair_review(run, review.revision).await.unwrap();
        let budget = db.repair_budget(run).await.unwrap();
        assert_eq!(
            (
                budget.cycles,
                budget.attempts[&ui],
                budget.attempts[&backend]
            ),
            (2, 2, 1)
        );

        // Either retire the UI fix before launch or let it fail while both
        // leases are active. In both paths the backend grant survives.
        let active = if queued {
            set(&db, project, Layer::Ceilings, &[(Limit::Attempts, 1)]).await;
            None
        } else {
            let a = db.reserve(&provider()).await.unwrap().unwrap();
            let b = db.reserve(&provider()).await.unwrap().unwrap();
            let (ui_fix, backend_fix) = if a.task.objective.contains(UI) {
                (a, b)
            } else {
                (b, a)
            };
            db.observe(ui_fix.lease.operation, Observation::Failed)
                .await
                .unwrap();
            Some(backend_fix)
        };
        let inbox = db.budget_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 1);
        let prior = &inbox[0].stop;
        assert_eq!(prior.limit, Limit::Attempts);
        assert_eq!(prior.problems, [ui.clone()].into());
        db.answer_budget(RequestId::new(), prior, BudgetAnswer::Manual)
            .await
            .unwrap();
        set(&db, project, Layer::Ceilings, &[(Limit::RepairCycles, 2)]).await;
        let surviving = match active {
            Some(grant) => grant,
            None => db.reserve(&provider()).await.unwrap().unwrap(),
        };
        assert!(surviving.task.objective.contains(BACKEND));
        db.observe(surviving.lease.operation, Observation::Failed)
            .await
            .unwrap();
        db.close().await;

        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let stopped = db.review(run).await.unwrap().unwrap();
        assert_eq!(stopped.stage, Stage::Exhausted);
        assert_eq!(stopped.stopped, [ui, backend.clone()].into());
        let inbox = db.budget_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 1);
        let stop = &inbox[0].stop;
        assert_ne!(stop.id, prior.id);
        assert_eq!(stop.problems, [backend].into());
        assert_eq!(
            (stop.limit, stop.maximum, stop.used),
            (Limit::RepairCycles, 2, 2)
        );
        assert_eq!(db.repair_budget(run).await.unwrap(), budget);
    }
}
