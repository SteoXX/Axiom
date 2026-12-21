//! Project-scoped, append-only agent revisions. Concurrent edits and run
//! creation serialize on the same short write lock.
use crate::SqliteJournal;
use axiom_engine::{
    clarification::ProjectId,
    history,
    ids::RunId,
    profiles::{Catalog, Change, Error, Pins, Profile, Role},
};
use sqlx::SqliteConnection;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

pub(super) async fn read(db: &mut SqliteConnection, project: ProjectId) -> Result<Catalog, Error> {
    let row: Option<(i64, String, String)> = sqlx::query_as(
        "SELECT revision,copies,selected FROM agent_profiles
         WHERE project_id=? ORDER BY revision DESC LIMIT 1",
    )
    .bind(project.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    let mut catalog = Catalog::default();
    if let Some((revision, copies, selected)) = row {
        catalog.revision = revision;
        catalog
            .profiles
            .extend(serde_json::from_str::<Vec<Profile>>(&copies).map_err(storage)?);
        catalog.selected = serde_json::from_str(&selected).map_err(storage)?;
        catalog.validate().map_err(storage)?;
    }
    Ok(catalog)
}

async fn project_exists(db: &mut SqliteConnection, project: ProjectId) -> Result<(), Error> {
    let present: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id=? AND archived=0)")
            .bind(project.to_string())
            .fetch_one(db)
            .await
            .map_err(storage)?;
    present.then_some(()).ok_or(Error::Missing)
}

impl SqliteJournal {
    pub async fn profiles(&self, project: ProjectId) -> Result<Catalog, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        project_exists(&mut tx, project).await?;
        let catalog = read(&mut tx, project).await?;
        tx.commit().await.map_err(storage)?;
        Ok(catalog)
    }

    pub async fn change_profiles(
        &self,
        project: ProjectId,
        expected: i64,
        change: Change,
    ) -> Result<Catalog, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        project_exists(&mut tx, project).await?;
        let catalog = read(&mut tx, project).await?;
        if catalog.revision != expected {
            return Err(Error::Stale);
        }
        let next = catalog.changed(change)?;
        sqlx::query(
            "INSERT INTO agent_profiles(project_id,revision,copies,selected) VALUES(?,?,?,?)",
        )
        .bind(project.to_string())
        .bind(next.revision)
        .bind(serde_json::to_string(&next.profiles[Role::ALL.len()..]).map_err(storage)?)
        .bind(serde_json::to_string(&next.selected).map_err(storage)?)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        crate::automation::expire(&mut tx, Some(project))
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(next)
    }

    pub async fn run_profiles(&self, run: RunId) -> Result<Option<Pins>, Error> {
        Ok(self
            .run_settings(run)
            .await
            .map_err(|e| match e {
                history::Error::Missing => Error::Missing,
                _ => Error::Storage,
            })?
            .and_then(|s| s.profiles.map(|p| *p)))
    }
}
