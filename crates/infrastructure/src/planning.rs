use crate::{SqliteJournal, timeline::Disposition};
use axiom_engine::{
    clarification::ProjectId,
    decisions::{Decision, Error as DecisionError},
    ids::RunId,
    planning::{Error, Generation, Journal, State},
    settings::EffectiveSettings,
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
        let mut decisions = self
            .latest_generations(project)
            .await?
            .into_iter()
            .filter_map(|g| g.decision().transpose())
            .collect::<Result<Vec<_>, _>>()?;
        // Blocked tasks first, then external handoffs, then new planning.
        // Stable sorting preserves the original arrival order within a class.
        use axiom_engine::decisions::Owner;
        decisions.sort_by_key(|d| match d.context.owner {
            Owner::Task(_) => 0,
            Owner::T3 { .. } => 1,
            Owner::Planner => 2,
        });
        Ok(decisions)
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
             ) ORDER BY recorded_at, rowid",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
        tokio::task::spawn_blocking(move || rows.into_iter().map(decode).collect())
            .await
            .map_err(|_| Error::Storage)?
    }
}

// Revalidate the exact selected catalog rows inside the same write lock as
// the intent and settings freeze. A changed path with a reused ID is stale.
pub(super) async fn guard(db: &mut sqlx::SqliteConnection, next: &Generation) -> Result<(), Error> {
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
    let product = next.protocol == axiom_engine::planning::Protocol::Product
        && w.registrations.is_empty()
        && next.input.repositories.is_empty()
        && w.plan.is_none();
    if !product && !w.matches(&repos) {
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
    Ok(())
}

pub(super) async fn persist(
    db: &mut sqlx::SqliteConnection,
    next: &Generation,
) -> Result<(), Error> {
    persist_with_prompt(db, next, prepared_bytes(next)).await
}

fn prepared_bytes(next: &Generation) -> Option<i64> {
    if next.state != State::Launching {
        return None;
    }
    // A legacy or synthetic snapshot may not support today's encoder. An
    // absent measurement must not change its original receipt semantics.
    next.prompt()
        .ok()
        .and_then(|text| text.len().try_into().ok())
}

async fn persist_with_prompt(
    db: &mut sqlx::SqliteConnection,
    next: &Generation,
    prompt_bytes: Option<i64>,
) -> Result<(), Error> {
    let result = sqlx::query(
            "INSERT INTO planning (run_id, sequence, plan_id, state, project_id)
             SELECT ?1, ?2, ?3,
                    CASE WHEN ?6 IS NULL THEN ?4 ELSE json_insert(?4,'$.prepared_prompt_bytes',?6) END,
                    ?5
             WHERE ?2 = 1 + (SELECT coalesce(max(sequence), 0) FROM planning WHERE run_id = ?1)
             AND NOT EXISTS (SELECT 1 FROM schedules WHERE run_id = ?1)
             AND (?2 = 1 OR EXISTS (
                 SELECT 1 FROM planning WHERE run_id = ?1 AND sequence = ?2 - 1 AND plan_id = ?3 AND project_id = ?5
             ))",
        )
        .bind(next.input.run.to_string())
        .bind(next.sequence)
        .bind(next.id.to_string())
        .bind(serde_json::to_string(next).map_err(|_| Error::Storage)?)
        .bind(next.input.project.to_string())
        .bind(prompt_bytes)
        .execute(&mut *db)
        .await
        .map_err(|_| Error::Storage)?;
    if result.rows_affected() != 1 {
        return Err(Error::Stale);
    }
    crate::history::record(db, axiom_engine::history::Event::planning(next), None)
        .await
        .map_err(|_| Error::Storage)?;
    guard(db, next).await?;
    Ok(())
}

impl Journal for SqliteJournal {
    async fn record_inspection(&self, run: &Generation, confirmed: bool) -> Result<(), Error> {
        crate::history::inspection(
            &self.pool,
            axiom_engine::history::Workflow::Planning,
            run.input.run,
            run.sequence,
            confirmed,
        )
        .await
        .map_err(|_| Error::Storage)
    }

    async fn generation(&self, run: RunId) -> Result<Option<Generation>, Error> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT project_id, run_id, sequence, plan_id, state FROM planning
             WHERE run_id = ?1 ORDER BY sequence DESC LIMIT 1",
        )
        .bind(run.to_string())
        .fetch_optional(&self.pool)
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
        let prepared_prompt_bytes = prepared_bytes(next);
        let profile = self.starting(next.state == State::Launching).await;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| Error::Storage)?;
        if next.sequence == 1 && next.plan().is_some_and(|p| p.repair.is_some()) {
            return Err(Error::Stale);
        }
        persist_with_prompt(&mut tx, next, prepared_prompt_bytes).await?;
        if next.state == State::Launching {
            let mut a = crate::ai_usage::current(&mut tx, next.input.run)
                .await
                .map_err(|_| Error::Storage)?;
            if self.automation.is_some() {
                a.require_review();
            }
            if !a.allows(axiom_engine::analytics::Role::Planning, 0)
                || !a.allows_prompt(prepared_prompt_bytes.and_then(|n| n.try_into().ok()))
            {
                return Err(Error::Limit);
            }
        }
        self.record_input(&mut tx, next.input.run)
            .await
            .map_err(|_| Error::Storage)?;
        if next.sequence == 1
            && let Some(grant) = &self.automation
        {
            grant.record(&mut tx, next).await?;
        }
        if next.state == State::Launching
            && let Some(pin) = next.agent(axiom_engine::profiles::Slot::Planner)?
        {
            let launches: i64 = sqlx::query_scalar("SELECT count(*) FROM planning WHERE run_id=? AND json_extract(state,'$.state')='Launching'")
                .bind(next.input.run.to_string()).fetch_one(&mut *tx).await.map_err(|_| Error::Storage)?;
            if launches > i64::from(pin.profile.definition.budget) {
                return Err(Error::Limit);
            }
        }
        if let Some(provider) = &profile
            && let Some(decision) = next.routing(axiom_engine::profiles::Slot::Planner, false)?
        {
            let decision =
                crate::routing::admitted(decision, next, provider, 1).map_err(|_| Error::Limit)?;
            crate::routing::record(
                &mut tx,
                next,
                axiom_engine::routing::Point::Planning(next.revision),
                &decision,
            )
            .await
            .map_err(|_| Error::Storage)?;
        }
        if let Some(profile) = profile
            && !crate::history::within_capacity(&mut tx, next.input.run, &profile)
                .await
                .map_err(|_| Error::Storage)?
        {
            return Err(Error::Limit);
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }
}

impl SqliteJournal {
    /// Match local answers or a confirmed transition of the same native
    /// thread. Report why an expired question can no longer be answered.
    pub async fn decision_archive(
        &self,
        project: Option<ProjectId>,
    ) -> Result<Vec<(Decision, Disposition)>, DecisionError> {
        let rows: Vec<(String, String, i64, String, String, String)> = sqlx::query_as(
            "SELECT p.project_id,p.run_id,p.sequence,p.plan_id,p.state,n.state
             FROM planning p JOIN planning n ON n.run_id=p.run_id AND n.sequence=p.sequence+1
             WHERE (?1 IS NULL OR p.project_id=?1)
             AND (json_type(p.state,'$.state.Options') IS NOT NULL
                  OR json_type(p.state,'$.state.NeedsInput') IS NOT NULL
                  OR json_type(p.state,'$.state.TaskQuestion') IS NOT NULL
                  OR json_extract(p.state,'$.state')='NativePending')
             ORDER BY p.recorded_at DESC,p.rowid DESC",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(|_| DecisionError::Storage)?;
        tokio::task::spawn_blocking(move || {
            let mut archive = Vec::new();
            for (project, run, sequence, id, state, next) in rows {
                let previous = decode((project, run, sequence, id, state))?;
                let Some(decision) = previous.decision()? else {
                    continue;
                };
                let after: Generation =
                    serde_json::from_str(&next).map_err(|_| DecisionError::Storage)?;
                let native = previous.state == State::NativePending
                    && previous
                        .binding
                        .as_ref()
                        .zip(after.binding.as_ref())
                        .is_some_and(|(a, b)| a.same_turn(b))
                    && previous.revision == after.revision;
                if native && after.state == State::NativePending {
                    continue;
                }
                let disposition = match &after.state {
                    State::Clarified(answer) if answer.decision == decision => {
                        Disposition::Answered(answer.answer.clone())
                    }
                    State::Interrupted | State::Failed | State::ModelRejected => {
                        Disposition::Interrupted
                    }
                    State::Review
                    | State::Running
                    | State::Product(_)
                    | State::NonExecutable { .. }
                    | State::NeedsInput { .. }
                    | State::Options(_)
                        if native =>
                    {
                        Disposition::Resolved
                    }
                    _ if previous.revision != after.revision => Disposition::Revised,
                    _ => Disposition::Expired,
                };
                archive.push((decision, disposition));
            }
            Ok(archive)
        })
        .await
        .map_err(|_| DecisionError::Storage)?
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
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::raw_sql(
            "DROP TABLE catalog; DROP TABLE planning; PRAGMA user_version = 4;
             INSERT INTO features (revision, state) VALUES (1, 'existing')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let state: String = sqlx::query_scalar("SELECT state FROM features")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(state, "existing");
        assert!(db.generation(RunId::new()).await.unwrap().is_none());
    }
}
