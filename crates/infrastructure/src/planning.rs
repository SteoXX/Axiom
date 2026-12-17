use crate::SqliteJournal;
use axiom_engine::{
    clarification::ProjectId,
    decisions::{Decision, Error as DecisionError},
    ids::RunId,
    planning::{Error, Generation, Journal, State},
    settings::{EffectiveSettings, Limit},
};

type Row = (String, String, i64, String, String);

fn decode((project, run, sequence, id, state): Row) -> Result<Generation, Error> {
    let g: Generation = serde_json::from_str(&state).map_err(|_| Error::Storage)?;
    if g.sequence != sequence
        || g.id.to_string() != id
        || g.input.run.to_string() != run
        || g.input.project.to_string() != project
    {
        return Err(Error::Storage);
    }
    Ok(g)
}

impl SqliteJournal {
    /// Each run can expose only its latest decision. A replacement snapshot
    /// makes earlier questions immediately ineligible for a reply.
    pub async fn inbox(&self, project: Option<ProjectId>) -> Result<Vec<Decision>, DecisionError> {
        self.latest_generations(project)
            .await?
            .into_iter()
            .filter_map(|g| g.decision().transpose())
            .collect()
    }

    /// Latest snapshots for this project only, including unresolved launches.
    pub async fn generations(&self, project: ProjectId) -> Result<Vec<Generation>, Error> {
        self.latest_generations(Some(project)).await
    }

    pub(crate) async fn latest_generations(
        &self,
        project: Option<ProjectId>,
    ) -> Result<Vec<Generation>, Error> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT project_id, run_id, sequence, plan_id, state FROM planning
             WHERE (run_id, sequence) IN (
                SELECT run_id, max(sequence) FROM planning WHERE ?1 IS NULL OR project_id = ?1 GROUP BY run_id
             ) ORDER BY run_id",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.0)
        .await
        .map_err(|_| Error::Storage)?;
        tokio::task::spawn_blocking(move || rows.into_iter().map(decode).collect())
            .await
            .map_err(|_| Error::Storage)?
    }
}

// Revalidate the exact selected catalog rows inside the same write lock as
// the intent and settings freeze. A changed path with a reused ID is stale.
async fn guard(db: &mut sqlx::SqliteConnection, next: &Generation) -> Result<(), Error> {
    let Some(w) = &next.workspace else {
        return Ok(());
    };
    let project = next.input.project.to_string();
    let registered: Option<String> = sqlx::query_scalar(
        "SELECT repositories FROM projects WHERE id=? AND local_t3=? AND archived=0",
    )
    .bind(&project)
    .bind(next.t3_project.to_string())
    .fetch_optional(&mut *db)
    .await
    .map_err(|_| Error::Storage)?;
    let repos: Vec<_> =
        serde_json::from_str(&registered.ok_or(Error::Stale)?).map_err(|_| Error::Storage)?;
    if !w.matches(&repos) {
        return Err(Error::Stale);
    }
    let frozen: String = sqlx::query_scalar("SELECT settings FROM runs WHERE run_id=?")
        .bind(next.input.run.to_string())
        .fetch_one(&mut *db)
        .await
        .map_err(|_| Error::Storage)?;
    if serde_json::from_str::<EffectiveSettings>(&frozen).map_err(|_| Error::Storage)? != w.settings
    {
        return Err(Error::Stale);
    }
    if next.state == State::Launching {
        let (global, local): (i64, i64) = sqlx::query_as(
            "SELECT count(*), count(*) FILTER(WHERE project_id=?)
           FROM runs JOIN requests USING(request_id) JOIN progress USING(run_id)
           WHERE revision=(SELECT max(p.revision) FROM progress p WHERE p.run_id=runs.run_id)
           AND json_extract(status,'$')='Active'",
        )
        .bind(&project)
        .fetch_one(&mut *db)
        .await
        .map_err(|_| Error::Storage)?;
        let current = crate::settings::read(db, Some(next.input.project))
            .await
            .map_err(|_| Error::Storage)?;
        for (limit, used) in [(Limit::GlobalAgents, global), (Limit::ProjectAgents, local)] {
            let cap = w.settings.limits[&limit].value.min(
                current
                    .ceilings
                    .limits
                    .get(&limit)
                    .copied()
                    .unwrap_or(u16::MAX),
            );
            if used > i64::from(cap) {
                return Err(Error::Limit);
            }
        }
    }
    Ok(())
}

impl Journal for SqliteJournal {
    async fn generation(&self, run: RunId) -> Result<Option<Generation>, Error> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT project_id, run_id, sequence, plan_id, state FROM planning
             WHERE run_id = ?1 ORDER BY sequence DESC LIMIT 1",
        )
        .bind(run.to_string())
        .fetch_optional(&self.0)
        .await
        .map_err(|_| Error::Storage)?;
        row.map(decode).transpose()
    }

    async fn append(&self, next: &Generation) -> Result<(), Error> {
        if let Some(w) = &next.workspace
            && next.state == State::Launching
        {
            for repo in &w.registrations {
                crate::catalog::checkout_status(&repo.registration.target)
                    .await
                    .map_err(|_| {
                        Error::Invalid(axiom_engine::planning::Invalid::Repository(repo.id))
                    })?;
            }
        }
        let mut tx = self
            .0
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        let result = sqlx::query(
            "INSERT INTO planning (run_id, sequence, plan_id, state, project_id)
             SELECT ?1, ?2, ?3, ?4, ?5
             WHERE ?2 = 1 + (SELECT coalesce(max(sequence), 0) FROM planning WHERE run_id = ?1)
             AND (?2 = 1 OR EXISTS (
                 SELECT 1 FROM planning WHERE run_id = ?1 AND sequence = ?2 - 1 AND plan_id = ?3 AND project_id = ?5
             ))",
        )
        .bind(next.input.run.to_string())
        .bind(next.sequence)
        .bind(next.id.to_string())
        .bind(serde_json::to_string(next).map_err(|_| Error::Storage)?)
        .bind(next.input.project.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        crate::history::record(&mut tx, axiom_engine::history::Event::planning(next), None)
            .await
            .map_err(|_| Error::Storage)?;
        guard(&mut tx, next).await?;
        tx.commit().await.map_err(|_| Error::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn v4_upgrade_preserves_feature_state_without_authorizing_planning() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        sqlx::raw_sql(include_str!("../tests/fixtures/before_v7.sql"))
            .execute(&db.0)
            .await
            .unwrap();
        sqlx::raw_sql(
            "DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version = 4;
             INSERT INTO features (revision, state) VALUES (1, 'existing')",
        )
        .execute(&db.0)
        .await
        .unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let state: String = sqlx::query_scalar("SELECT state FROM features")
            .fetch_one(&db.0)
            .await
            .unwrap();
        assert_eq!(state, "existing");
        assert!(db.generation(RunId::new()).await.unwrap().is_none());
    }
}
