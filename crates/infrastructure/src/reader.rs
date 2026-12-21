//! UI snapshots cannot initialize, migrate or append to a profile.
use super::*;

impl SqliteJournal {
    pub async fn open_read_only(directory: &Path) -> Result<Self, Error> {
        if !directory.is_absolute() {
            return Err(Error::Storage);
        }
        let path = directory.join("clarifications.sqlite3");
        if !tokio::fs::symlink_metadata(&path)
            .await
            .is_ok_and(|m| m.is_file())
        {
            return Err(Error::Storage);
        }
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(SqliteConnectOptions::new().filename(path).read_only(true))
            .await
            .map_err(|_| Error::Storage)?;
        match sqlx::query_scalar::<_, i64>("PRAGMA user_version")
            .fetch_one(&pool)
            .await
            .map_err(|_| Error::Storage)?
        {
            SCHEMA_VERSION => Ok(Self {
                automation: None,
                input: None,
                automation_owners: Default::default(),
                instance: axiom_engine::ids::RequestId::new(),
                pool,
                start_profile: || Box::pin(async { Provider::default() }),
            }),
            n if n > SCHEMA_VERSION => Err(Error::NewerSchema),
            _ => Err(Error::Storage),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::catalog::Change;

    #[tokio::test]
    async fn desktop_snapshots_follow_commits_but_cannot_migrate_or_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        assert!(SqliteJournal::open_read_only(path).await.is_err());
        assert!(!path.join("clarifications.sqlite3").exists());
        let writer = SqliteJournal::open(path).await.unwrap();
        let reader = SqliteJournal::open_read_only(path).await.unwrap();
        assert!(
            reader
                .change_catalog(0, Change::Create("Forbidden".into(), None))
                .await
                .is_err()
        );
        assert!(writer.catalog().await.unwrap().projects.is_empty());
        writer
            .change_catalog(0, Change::Create("Saved".into(), None))
            .await
            .unwrap();
        assert_eq!(reader.catalog().await.unwrap().projects[0].name, "Saved");
        reader.close().await;
        writer.close().await;
    }
}
