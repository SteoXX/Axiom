//! Project policy uses the same write lock as the first planning intent.
//! Selections commit with their own launch reservation, never after dispatch.
use crate::SqliteJournal;
use axiom_engine::{
    clarification::ProjectId,
    ids::RunId,
    routing::{Decision, Error, Policy, Record},
};
use sqlx::SqliteConnection;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

pub(super) async fn read(db: &mut SqliteConnection, project: ProjectId) -> Result<Policy, Error> {
    let saved: Option<String> = sqlx::query_scalar(
        "SELECT policy FROM routing_policies WHERE project_id=? ORDER BY revision DESC LIMIT 1",
    )
    .bind(project.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    let policy: Policy = saved
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(storage)?
        .unwrap_or_default();
    policy.validate().map_err(storage)?;
    Ok(policy)
}

async fn project_policy(db: &mut SqliteConnection, project: ProjectId) -> Result<Policy, Error> {
    let present: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id=? AND archived=0)")
            .bind(project.to_string())
            .fetch_one(&mut *db)
            .await
            .map_err(storage)?;
    if !present {
        return Err(Error::Missing);
    }
    read(db, project).await
}

fn decode(point: &str, decision: &str) -> Result<Record, Error> {
    let decision: Decision = serde_json::from_str(decision).map_err(storage)?;
    if decision.chosen.is_none() || decision != decision.replay() {
        return Err(Error::Storage);
    }
    Ok(Record {
        point: serde_json::from_str(point).map_err(storage)?,
        decision,
    })
}

impl SqliteJournal {
    pub async fn routing(&self, project: ProjectId) -> Result<Policy, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let policy = project_policy(&mut tx, project).await?;
        tx.commit().await.map_err(storage)?;
        Ok(policy)
    }

    pub async fn save_routing(
        &self,
        project: ProjectId,
        mut policy: Policy,
    ) -> Result<Policy, Error> {
        policy.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if project_policy(&mut tx, project).await?.revision != policy.revision {
            return Err(Error::Stale);
        }
        policy.revision = policy.revision.checked_add(1).ok_or(Error::Invalid)?;
        sqlx::query("INSERT INTO routing_policies(project_id,revision,policy) VALUES(?,?,?)")
            .bind(project.to_string())
            .bind(policy.revision)
            .bind(serde_json::to_string(&policy).map_err(storage)?)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(policy)
    }

    pub async fn routes(&self, run: RunId) -> Result<Vec<Record>, Error> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT point,decision FROM route_decisions WHERE run_id=? ORDER BY id")
                .bind(run.to_string())
                .fetch_all(&self.pool)
                .await
                .map_err(storage)?;
        rows.into_iter().map(|(p, d)| decode(&p, &d)).collect()
    }
}
