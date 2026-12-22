use super::*;
use axiom_engine::{ids::RepositoryId, settings::Settings};

fn batch(keys: &[&str]) -> BTreeSet<ProblemId> {
    keys.iter().map(|s| ProblemId::parse(s).unwrap()).collect()
}

async fn setup(dir: &std::path::Path, settings: Settings) -> (SqliteJournal, ProjectId, RunId) {
    let db = SqliteJournal::open(dir).await.unwrap();
    let run = RunId::new();
    let owner = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let request = RequestId::new();
    sqlx::query(r#"INSERT INTO requests VALUES(?,?,'{"workflow":"Planning"}')"#)
        .bind(request.to_string())
        .bind(owner.to_string())
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO runs(run_id,request_id,settings) VALUES(?,?,?)")
        .bind(run.to_string())
        .bind(request.to_string())
        .bind(encode(&settings.effective().unwrap()).unwrap())
        .execute(&db.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO planning(project_id,run_id,sequence,plan_id,state) VALUES(?,?,1,?,'{}')",
    )
    .bind(owner.to_string())
    .bind(run.to_string())
    .bind(request.to_string())
    .execute(&db.pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO schedules(project_id,run_id,plan_sequence,sequence,command_id,kind,state,status)
                 VALUES(?,?,1,1,?,'Observe','{}',json_quote('Finished'))")
        .bind(owner.to_string()).bind(run.to_string()).bind(request.to_string()).execute(&db.pool).await.unwrap();
    (db, owner, run)
}

impl SqliteJournal {
    async fn reserve_repair(
        &self,
        run: RunId,
        operation: OperationId,
        problems: BTreeSet<ProblemId>,
    ) -> Result<RepairOutcome, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let (result, _) = reserve_repair(&mut tx, run, operation, problems).await?;
        tx.commit().await.map_err(storage)?;
        Ok(result)
    }

    async fn verified_repairs(
        &self,
        run: RunId,
        expected: &RepairBudget,
        problems: &BTreeSet<ProblemId>,
    ) -> Result<(), Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let review = OperationId::new();
        let vector = [(RepositoryId::new(), "a".repeat(40).try_into().unwrap())].into();
        record_verification(&mut tx, run, review, 1, &vector, problems).await?;
        resolve(&mut tx, run, review, expected, problems).await?;
        tx.commit().await.map_err(storage)
    }
}
#[tokio::test]
async fn repeated_problem_and_operation_replay_survive_reopen_and_competing_writers() {
    let dir = tempfile::tempdir().unwrap();
    let (db, a, run) = setup(dir.path(), Settings::default()).await;
    let b = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let op = OperationId::new();
    let keys = batch(&["api", "data"]);
    let (x, y) = tokio::join!(
        db.reserve_repair(run, op, keys.clone()),
        other.reserve_repair(run, op, keys.clone())
    );
    let receipts = [x.unwrap(), y.unwrap()];
    assert!(receipts.contains(&RepairOutcome::Granted { cycle: 1 }));
    assert!(receipts.contains(&RepairOutcome::AlreadyGranted { cycle: 1 }));
    assert_eq!(
        db.reserve_repair(run, op, batch(&["api"])).await,
        Err(Error::Stale)
    );
    let before = db.repair_budget(run).await.unwrap();
    let problem = batch(&["api"]);
    assert_eq!(
        other
            .reserve_repair(run, OperationId::new(), problem.clone())
            .await
            .unwrap(),
        RepairOutcome::Granted { cycle: 2 }
    );
    assert_eq!(
        db.verified_repairs(run, &before, &problem).await,
        Err(Error::Stale)
    );
    let (x, y) = tokio::join!(
        db.reserve_repair(run, OperationId::new(), keys.clone()),
        other.reserve_repair(run, OperationId::new(), problem.clone())
    );
    let RepairOutcome::Decision(stop) = x.unwrap() else {
        panic!()
    };
    assert_eq!(y.unwrap(), RepairOutcome::Decision(stop.clone()));
    assert_eq!(stop.problems, problem);
    assert_eq!(
        (stop.limit, stop.used, stop.maximum),
        (Limit::Attempts, 2, 2)
    );
    assert!(db.budget_inbox(Some(b)).await.unwrap().is_empty());
    assert_eq!(db.budget_inbox(Some(a)).await.unwrap()[0].stop, stop);
    let spent = db.repair_budget(run).await.unwrap();
    assert_eq!(spent.attempts[&ProblemId::parse("data").unwrap()], 1);
    let manual = RequestId::new();
    let halt = RequestId::new();
    let (x, y) = tokio::join!(
        db.answer_budget(manual, &stop, Resolution::Manual),
        other.answer_budget(halt, &stop, Resolution::Stop)
    );
    assert!(matches!(
        (x, y),
        (Ok(()), Err(Error::Stale)) | (Err(Error::Stale), Ok(()))
    ));
    let (sequence, version, command): (i64, i64, String) = sqlx::query_as(
        "SELECT sequence,format_version,command_id FROM budget_answers WHERE decision=?",
    )
    .bind(stop.id.to_string())
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!((sequence, version), (1, 1));
    assert_eq!(command, if x.is_ok() { manual } else { halt }.to_string());
    other.close().await;
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        db.reserve_repair(run, OperationId::new(), keys)
            .await
            .unwrap(),
        RepairOutcome::Decision(stop)
    );
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert_eq!(db.repair_budget(run).await.unwrap(), spent);
}

#[tokio::test]
async fn verified_resolutions_end_only_their_streak_and_never_grant_a_fourth_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _, run) = setup(dir.path(), Settings::default()).await;
    let problem = batch(&["translation"]);
    for cycle in 1..=3 {
        assert_eq!(
            db.reserve_repair(run, OperationId::new(), problem.clone())
                .await
                .unwrap(),
            RepairOutcome::Granted { cycle }
        );
        let saved = db.repair_budget(run).await.unwrap();
        db.verified_repairs(run, &saved, &problem).await.unwrap();
    }
    let RepairOutcome::Decision(stop) = db
        .reserve_repair(run, OperationId::new(), problem)
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (stop.limit, stop.maximum, stop.used),
        (Limit::RepairCycles, 3, 3)
    );
    assert_eq!(
        db.reserve_repair(run, OperationId::new(), batch(&["different"]))
            .await
            .unwrap(),
        RepairOutcome::Decision(stop)
    );
    assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
}

#[tokio::test]
async fn v13_migration_preserves_frozen_zero_without_inventing_a_repair() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.next_run.limits.insert(Limit::RepairCycles, 0);
    let (db, _, run) = setup(dir.path(), settings).await;
    let original = db.run_settings(run).await.unwrap();
    db.close().await;
    let options = SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
    let mut previous = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql(
        "DROP VIEW active_budget_decisions; DROP TABLE repair_verifications; DROP TABLE repair_events; DROP TABLE budget_answers; DROP TABLE budget_decisions;
         PRAGMA user_version=13",
    )
    .execute(&mut previous)
    .await
    .unwrap();
    previous.close().await.unwrap();

    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.run_settings(run).await.unwrap(), original);
    assert_eq!(
        db.repair_budget(run).await.unwrap(),
        RepairBudget::default()
    );
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert!(matches!(
        db.reserve_repair(run, OperationId::new(), batch(&["api"]))
            .await
            .unwrap(),
        RepairOutcome::Decision(_)
    ));
    assert_eq!(
        db.repair_budget(run).await.unwrap(),
        RepairBudget::default()
    );
}

#[tokio::test]
async fn only_bound_verification_ends_the_exhausted_streak_and_expires_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _, run) = setup(dir.path(), Settings::default()).await;
    let keys = batch(&["api", "data"]);
    for _ in 0..2 {
        db.reserve_repair(run, OperationId::new(), keys.clone())
            .await
            .unwrap();
    }
    let repair = OperationId::new();
    let RepairOutcome::Decision(stop) = db.reserve_repair(run, repair, keys.clone()).await.unwrap()
    else {
        panic!()
    };
    let expected = db.repair_budget(run).await.unwrap();
    let api = batch(&["api"]);
    let mut tx = db.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    let review = OperationId::new();
    assert_eq!(
        resolve(&mut tx, run, review, &expected, &api).await,
        Err(Error::Stale)
    );
    assert_eq!(
        record_verification(&mut tx, run, review, 1, &Vector::new(), &api).await,
        Err(Error::Stale)
    );
    let vector = [(RepositoryId::new(), "a".repeat(40).try_into().unwrap())].into();
    assert_eq!(
        record_verification(&mut tx, run, review, 2, &vector, &api).await,
        Err(Error::Stale)
    );
    record_verification(&mut tx, run, review, 1, &vector, &api)
        .await
        .unwrap();
    assert_eq!(
        resolve(&mut tx, run, review, &expected, &keys).await,
        Err(Error::Stale)
    );
    assert_eq!(budget(&mut tx, run).await.unwrap(), expected);
    resolve(&mut tx, run, review, &expected, &api)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let data = batch(&["data"]);
    let pending = db.budget_inbox(None).await.unwrap();
    assert_eq!(pending[0].stop.problems, data);
    assert_eq!(
        db.answer_budget(RequestId::new(), &stop, Resolution::Manual)
            .await,
        Err(Error::Stale)
    );
    // A later operation sees only the unresolved part of the same decision.
    let later = OperationId::new();
    let reduced = db.reserve_repair(run, later, data.clone()).await.unwrap();
    assert_eq!(reduced, RepairOutcome::Decision(pending[0].stop.clone()));
    let replay = db.reserve_repair(run, later, data.clone()).await.unwrap();
    assert_eq!(replay, reduced);
    let RepairOutcome::Decision(receipt) = &replay else {
        panic!()
    };
    db.answer_budget(RequestId::new(), receipt, Resolution::Manual)
        .await
        .unwrap();
    let current = db.repair_budget(run).await.unwrap();
    db.verified_repairs(run, &current, &data).await.unwrap();
    assert_eq!(db.reserve_repair(run, later, data).await.unwrap(), reduced);
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert_eq!(
        db.reserve_repair(run, repair, keys).await.unwrap(),
        RepairOutcome::Decision(stop)
    );
    assert_eq!(
        db.reserve_repair(run, OperationId::new(), api)
            .await
            .unwrap(),
        RepairOutcome::Granted { cycle: 3 }
    );
}
