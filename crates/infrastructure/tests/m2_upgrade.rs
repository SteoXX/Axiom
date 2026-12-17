//! Frozen snapshots from the M2 journal at a40098a. The synthetic T3 answer
//! and GitHub create both lost their receipts. Only paths are substituted.
use axiom_engine::{clarification, delivery, feature};
use axiom_infrastructure::SqliteJournal;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::fs;

#[tokio::test]
async fn v4_keeps_interrupted_operations_and_their_exact_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let database = profile.join("clarifications.sqlite3");
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&database)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    // Build the old database from scratch. Versions 3 and 4 only changed
    // serialized records. Never downgrade a current database for this test.
    sqlx::raw_sql(concat!(
        include_str!("../migrations/0001_clarifications.sql"),
        include_str!("../migrations/0002_features.sql"),
        "PRAGMA user_version = 4;",
    ))
    .execute(&mut db)
    .await
    .unwrap();
    let mut old: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/m2-v4.json")).unwrap();
    let run = &mut old["features"];
    let root = profile.join("Alberi α");
    let path = root.join(run["id"].as_str().unwrap());
    let check = root.join(format!("{}-check", run["id"].as_str().unwrap()));
    for location in [&path, &check] {
        fs::create_dir_all(location).unwrap();
        fs::write(location.join("feature.txt"), "implementation").unwrap();
    }
    run["repository"] = serde_json::json!(profile.join("Città di prova"));
    run["path"] = serde_json::json!(path);
    run["implementation"]["evidence"]["directory"] = serde_json::json!(check);
    let feature = run.to_string();
    let clarification = old["clarifications"].to_string();
    sqlx::query("INSERT INTO features(revision, state) VALUES (12, ?)")
        .bind(&feature)
        .execute(&mut db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO clarifications(revision, state) VALUES (4, ?)")
        .bind(&clarification)
        .execute(&mut db)
        .await
        .unwrap();
    db.close().await.unwrap();

    for _ in 0..2 {
        let journal = SqliteJournal::open(profile).await.unwrap();
        let pending = clarification::Journal::current(&journal)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(pending.phase, clarification::Phase::Sending);
        assert!(pending.answer_key.is_some() && pending.thread.is_some());
        assert_eq!(pending, serde_json::from_str(&clarification).unwrap());
        let saved = feature::Journal::current(&journal).await.unwrap().unwrap();
        assert_eq!(saved, serde_json::from_str(&feature).unwrap());
        let intent = saved.delivery.as_ref().unwrap();
        assert_eq!(intent.state, delivery::State::Creating);
        assert_eq!(saved.verified_head(), Some(&intent.head));
        assert!(!saved.permits_replacement());
        assert_eq!(saved.path, path);
        assert_eq!(saved.check_path(), check);
        for location in [&path, &check] {
            assert_eq!(
                fs::read(location.join("feature.txt")).unwrap(),
                b"implementation"
            );
        }
        journal.close().await;
    }
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(database)
            .read_only(true),
    )
    .await
    .unwrap();
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut db)
        .await
        .unwrap();
    assert!(version > 4);
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT state FROM features UNION ALL SELECT state FROM clarifications")
            .fetch_all(&mut db)
            .await
            .unwrap();
    assert_eq!(rows, [feature, clarification]);
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&mut db)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
}
