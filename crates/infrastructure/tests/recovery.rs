use axiom_engine::{
    catalog::Change,
    clarification::{Error, Journal, Phase, Profile, ProjectId, Run, ThreadId, TurnId},
    ids::RunId,
};
use axiom_infrastructure::{
    SqliteJournal,
    recovery::{Cause, Pending, Target},
};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

#[test]
fn provider_failures_keep_distinct_recovery_guidance() {
    for (error, cause) in [
        (Error::Unavailable, Cause::ProviderUnavailable),
        (Error::Timeout, Cause::Timeout),
        (Error::Quota, Cause::Quota),
        (Error::Limit, Cause::Capacity),
        (Error::Uncertain, Cause::OriginalSession),
    ] {
        assert_eq!(Cause::from(error), cause);
    }
}

#[tokio::test]
async fn v17_profile_keeps_original_turn_and_engine_pause_with_stable_notices() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let t3 = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    let owner = db
        .change_catalog(0, Change::Create("Original project".into(), Some(t3)))
        .await
        .unwrap()
        .projects[0]
        .id;
    let run = Run {
        profile: Profile::LocalCodex,
        revision: 1,
        id: RunId::new().to_string().parse().unwrap(),
        project: t3,
        thread: Some(
            ThreadId::try_from("82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned()).unwrap(),
        ),
        first: Some(TurnId("original".into())),
        first_measurement: None,
        second_measurement: None,
        answer_key: Some(RunId::new().to_string().parse().unwrap()),
        second: None,
        phase: Phase::Sending,
    };
    db.append(&run).await.unwrap();
    db.pause_engine(0, true).await.unwrap();
    let control = db.engine_control().await.unwrap();
    db.close().await;

    let mut previous = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "DROP VIEW visible_recovery_notices; DROP TABLE recovery_notices; PRAGMA user_version=17",
    )
    .execute(&mut previous)
    .await
    .unwrap();
    let before: String = sqlx::query_scalar("SELECT state FROM clarifications")
        .fetch_one(&mut previous)
        .await
        .unwrap();
    assert!(SqliteJournal::open_read_only(dir.path()).await.is_err());
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.current().await.unwrap(), Some(run.clone()));
    assert_eq!(db.engine_control().await.unwrap(), control);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM clarifications")
            .fetch_one(&mut previous)
            .await
            .unwrap(),
        before
    );
    let mut pending = db.pending_recovery().await.unwrap();
    assert_eq!(pending.len(), 1);
    let operation = pending.pop().unwrap();
    assert!(matches!(&operation, Pending::Clarification(saved) if saved == &run));
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    let mut notice = operation
        .notice(&db, Cause::ProviderUnavailable)
        .await
        .unwrap();
    assert_eq!(
        notice.target,
        Target::Clarification(
            run.id.try_into().unwrap(),
            run.answer_key.unwrap().try_into().unwrap()
        )
    );
    assert_eq!(notice.project, Some(owner));
    db.save_recovery_notice(&notice).await.unwrap();
    notice.cause = Cause::Timeout;
    db.save_recovery_notice(&notice).await.unwrap();
    db.close().await;
    let reader = SqliteJournal::open_read_only(dir.path()).await.unwrap();
    assert_eq!(reader.recovery_inbox(None).await.unwrap(), [notice.clone()]);
    assert_eq!(reader.recovery_inbox(Some(owner)).await.unwrap(), [notice]);
    assert!(reader.recovery_inbox(Some(t3)).await.unwrap().is_empty());
    assert_eq!(reader.current().await.unwrap(), Some(run.clone()));
    let writer = SqliteJournal::open(dir.path()).await.unwrap();
    writer
        .append(&Run {
            revision: run.revision + 1,
            second: Some(TurnId("original-answer".into())),
            phase: Phase::Completed,
            ..run
        })
        .await
        .unwrap();
    assert!(reader.recovery_inbox(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_new_planning_revision_expires_the_old_recovery_target() {
    use axiom_engine::ids::PlanId;
    use axiom_engine::planning::{Generation, Journal, Model, Protocol, Revision, State};

    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let input = serde_json::from_str::<axiom_engine::planning::Input>(include_str!(
        "../examples/planning/simple.json"
    ))
    .unwrap();
    let run = input.run;
    let original = Generation {
        id: PlanId::new(),
        revision: Revision::FIRST,
        sequence: 1,
        t3_project: input.project,
        input,
        model: Model::SolMedium,
        protocol: Protocol::V3,
        workspace: None,
        binding: None,
        state: State::Launching,
    };
    Journal::append(&db, &original).await.unwrap();
    let mut pending = db.pending_recovery().await.unwrap();
    let notice = pending
        .pop()
        .unwrap()
        .notice(&db, Cause::Timeout)
        .await
        .unwrap();
    assert_eq!(
        notice.target,
        Target::Planning(run, original.id, original.revision)
    );
    db.save_recovery_notice(&notice).await.unwrap();
    assert_eq!(db.recovery_inbox(None).await.unwrap(), [notice]);

    let continuation = Generation {
        revision: Revision(original.revision.0.checked_add(1).unwrap()),
        sequence: 2,
        ..original
    };
    Journal::append(&db, &continuation).await.unwrap();
    assert!(db.recovery_inbox(None).await.unwrap().is_empty());
    let mut pending = db.pending_recovery().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending.pop().unwrap().target().unwrap(),
        Target::Planning(run, continuation.id, continuation.revision)
    );
}
