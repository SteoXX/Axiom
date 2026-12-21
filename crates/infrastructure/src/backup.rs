//! Snapshot a committed journal before the first migration statement.
//! A second connection can read while BEGIN IMMEDIATE excludes other writers.
//! SQLite includes committed WAL pages. Never copy a live database file.
use super::{Error, directory_builder};
use axiom_engine::ids::RequestId;
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::path::Path;
use tokio::fs;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

async fn reader(path: &Path) -> Result<SqliteConnection, Error> {
    SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(path).read_only(true))
        .await
        .map_err(storage)
}

pub(super) async fn snapshot(profile: &Path, database: &Path, version: i64) -> Result<(), Error> {
    let root = profile.join("backups");
    if let Err(e) = directory_builder(false).create(&root).await
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(Error::Storage);
    }
    let metadata = fs::symlink_metadata(&root).await.map_err(storage)?;
    if !metadata.is_dir() {
        return Err(Error::Storage);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 {
            return Err(Error::Storage);
        }
    }
    let dir = root.join(format!("v{version}-{}", RequestId::new()));
    directory_builder(false)
        .create(&dir)
        .await
        .map_err(storage)?;
    let partial = dir.join("snapshot.partial");
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    let file = options
        .write(true)
        .create_new(true)
        .open(&partial)
        .await
        .map_err(storage)?;
    let mut source = reader(database).await?;
    sqlx::query("VACUUM INTO ?")
        .bind(partial.to_str().ok_or(Error::Storage)?)
        .execute(&mut source)
        .await
        .map_err(storage)?;
    source.close().await.map_err(storage)?;
    file.sync_all().await.map_err(storage)?;
    drop(file);

    let mut copy = reader(&partial).await?;
    let saved: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut copy)
        .await
        .map_err(storage)?;
    let integrity: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&mut copy)
        .await
        .map_err(storage)?;
    copy.close().await.map_err(storage)?;
    if saved != version || integrity != "ok" {
        return Err(Error::Storage);
    }
    fs::rename(partial, dir.join("clarifications.sqlite3"))
        .await
        .map_err(storage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SCHEMA_VERSION, SqliteJournal};
    use axiom_engine::{catalog, profiles};

    async fn schema(path: &Path) -> i64 {
        sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut reader(&path.join("clarifications.sqlite3")).await.unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn preceding_schema_preserves_catalog_profiles_and_engine_fence_on_restore() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("Axiom · città nuova");
        let db = SqliteJournal::open(&profile).await.unwrap();
        let catalog = db
            .change_catalog(0, catalog::Change::Create("Sample".into(), None))
            .await
            .unwrap();
        let project = catalog.projects[0].id;
        let original = db.profiles(project).await.unwrap().profiles[0].id;
        let agents = db
            .change_profiles(project, 0, profiles::Change::Duplicate(original))
            .await
            .unwrap();
        let id = RequestId::new();
        assert_eq!(db.claim_request(id).await, Ok(true));
        db.pause_engine(0, true).await.unwrap();
        sqlx::raw_sql("DROP TABLE verification_grants; PRAGMA user_version=27;")
            .execute(&db.pool)
            .await
            .unwrap();
        db.close().await;
        assert!(!profile.join("backups").exists());
        let migrated = SqliteJournal::open(&profile).await.unwrap();
        migrated.close().await;
        let backup = std::fs::read_dir(profile.join("backups"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(schema(&backup).await, 27);
        let restored = temp.path().join("restored copy");
        std::fs::create_dir(&restored).unwrap();
        std::fs::copy(
            backup.join("clarifications.sqlite3"),
            restored.join("clarifications.sqlite3"),
        )
        .unwrap();
        for path in [&profile, &restored] {
            let reopened = SqliteJournal::open(path).await.unwrap();
            let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM verification_grants")
                .fetch_one(&reopened.pool)
                .await
                .unwrap();
            assert_eq!(grants, 0);
            assert_eq!(reopened.catalog().await.unwrap(), catalog);
            assert_eq!(reopened.profiles(project).await.unwrap(), agents);
            assert_eq!(reopened.engine_control().await, Ok((1, true)));
            assert_eq!(reopened.claim_request(id).await, Ok(false));
            reopened.close().await;
            assert_eq!(schema(path).await, SCHEMA_VERSION);
            assert_eq!(std::fs::read_dir(path.join("backups")).unwrap().count(), 1);
        }
    }

    #[tokio::test]
    async fn disk_full_rolls_back_admission_and_preserves_the_pause_after_cold_open() {
        let temp = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(temp.path()).await.unwrap();
        db.pause_engine(0, true).await.unwrap();
        let old = RequestId::new();
        assert_eq!(db.claim_request(old).await, Ok(true));
        // Constrain the one writer connection without filling the host filesystem.
        sqlx::raw_sql(
            "CREATE TABLE pressure(data BLOB);
             CREATE TEMP TRIGGER simulate_full AFTER INSERT ON engine_requests
             BEGIN INSERT INTO pressure VALUES (zeroblob(16777216)); END;",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query("PRAGMA max_page_count=1")
            .execute(&db.pool)
            .await
            .unwrap();
        let command = RequestId::new();
        assert!(db.claim_request(command).await.is_err());
        let err = sqlx::query("INSERT INTO pressure VALUES (zeroblob(16777216))")
            .execute(&db.pool)
            .await
            .unwrap_err();
        assert_eq!(
            err.as_database_error().unwrap().code().as_deref(),
            Some("13")
        );
        db.close().await;
        let reopened = SqliteJournal::open(temp.path()).await.unwrap();
        assert_eq!(reopened.engine_control().await, Ok((1, true)));
        assert_eq!(reopened.claim_request(old).await, Ok(false));
        assert_eq!(reopened.claim_request(command).await, Ok(true));
        assert_eq!(reopened.claim_request(command).await, Ok(false));
    }

    #[tokio::test]
    async fn failed_migration_rolls_back_and_never_replaces_a_previous_snapshot() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path();
        let db = SqliteJournal::open(profile).await.unwrap();
        // Schema 23 creates an index using $.build.pending.run. A conflicting
        // earlier table makes the last statement fail after schema 22 ran.
        sqlx::raw_sql(
            "DROP TABLE products; CREATE TABLE products(old TEXT);
            DROP TABLE functional_repairs; PRAGMA user_version=21;",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        db.close().await;
        let backups = profile.join("backups");
        std::fs::write(&backups, b"unrelated").unwrap();
        assert!(matches!(
            SqliteJournal::open(profile).await,
            Err(Error::Storage)
        ));
        assert_eq!(std::fs::read(&backups).unwrap(), b"unrelated");
        assert_eq!(schema(profile).await, 21);
        std::fs::remove_file(&backups).unwrap();
        for count in 1..=2 {
            assert!(matches!(
                SqliteJournal::open(profile).await,
                Err(Error::Storage)
            ));
            assert_eq!(schema(profile).await, 21);
            assert_eq!(std::fs::read_dir(&backups).unwrap().count(), count);
            for entry in std::fs::read_dir(&backups).unwrap() {
                assert_eq!(schema(&entry.unwrap().path()).await, 21);
            }
        }
    }
}
