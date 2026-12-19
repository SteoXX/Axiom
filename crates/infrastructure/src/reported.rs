//! Re-read the immutable observation from the journal. An IPC request can
//! select a report and a write prefix, never supply its own proof or plan.
use crate::{SqliteJournal, coordination, parallel, planning};
use axiom_engine::{
    clarification::ProjectId,
    defects::{Error, Observation, Outcome, Probe, Source},
    ids::{OperationId, RunId},
    planning::Generation,
};
use std::path::Path;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    pub async fn reproduce_report(
        &self,
        profile: &Path,
        probe: Probe,
    ) -> Result<Observation, Error> {
        if !matches!(probe.source, Source::Reported { .. }) {
            return Err(Error::Invalid);
        }
        if probe.command.is_empty() {
            return self.save_unverified(probe).await;
        }
        self.probe(profile, probe, Probe::classify_report).await
    }

    /// Saving an unverified report has no check intent and grants no execution.
    async fn save_unverified(&self, probe: Probe) -> Result<Observation, Error> {
        let Source::Reported {
            report,
            failure_line,
        } = &probe.source
        else {
            return Err(Error::Invalid);
        };
        if !report.valid() || !failure_line.is_empty() {
            return Err(Error::Invalid);
        }
        crate::defects::registered(&mut *self.pool.acquire().await.map_err(storage)?, &probe)
            .await?;
        let pin = parallel::pin(&probe.repository)
            .await
            .map_err(|_| Error::Unavailable)?;
        let operation = OperationId::new();
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        crate::defects::registered(&mut tx, &probe).await?;
        crate::defects::record_probe(&mut tx, operation, &pin, &probe).await?;
        sqlx::query("INSERT INTO functional_results(operation,outcome,report) VALUES(?,?,?)")
            .bind(operation.to_string())
            .bind(serde_json::to_string(&Outcome::NeedsEvidence).map_err(storage)?)
            .bind(serde_json::to_string(report).map_err(storage)?)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(Observation {
            operation,
            report: Some(*report.clone()),
            probe,
            base: pin.base,
            receipts: vec![],
            pending: None,
            outcome: Outcome::NeedsEvidence,
            defect: None,
            repair: None,
        })
    }

    pub async fn repair_report(
        &self,
        project: ProjectId,
        operation: OperationId,
        write: String,
    ) -> Result<RunId, Error> {
        let row = self.observation(project, operation).await?;
        if !matches!(row.probe.source, Source::Reported { .. })
            || row.probe.classify_report(&row.receipts) != (Outcome::Confirmed, row.report.clone())
        {
            return Err(Error::Denied);
        }
        self.create_repair(&row, write).await
    }

    pub(crate) async fn create_repair(
        &self,
        row: &Observation,
        write: String,
    ) -> Result<RunId, Error> {
        let defect = row.defect.ok_or(Error::Denied)?;
        let catalog = self.catalog().await.map_err(storage)?;
        let project = catalog.project(row.probe.project).ok_or(Error::Stale)?;
        if project.archived || !project.repositories.contains(&row.probe.repository) {
            return Err(Error::Stale);
        }
        let current = parallel::pin(&row.probe.repository)
            .await
            .map_err(|_| Error::Unavailable)?;
        if current.base != row.base {
            return Err(Error::Stale);
        }
        let settings = self
            .settings(project.id)
            .await
            .map_err(storage)?
            .effective()
            .map_err(storage)?;
        let plan = Generation::repair_plan(project, row, write, settings)?;
        let run = plan.input.run;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if coordination::paused(&mut tx).await.map_err(storage)? {
            return Err(Error::Denied);
        }
        planning::persist(&mut tx, &plan)
            .await
            .map_err(|e| match e {
                axiom_engine::planning::Error::Stale => Error::Stale,
                _ => Error::Storage,
            })?;
        let link = sqlx::query(
            "INSERT INTO functional_repairs(defect_id,operation,run_id)
             SELECT defect_id,operation,? FROM functional_results WHERE operation=? AND defect_id=?
             ON CONFLICT(defect_id) DO NOTHING",
        )
        .bind(run.to_string())
        .bind(row.operation.to_string())
        .bind(defect.to_string())
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        if link.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        tx.commit().await.map_err(storage)?;
        Ok(run)
    }
}
