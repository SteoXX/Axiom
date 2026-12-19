//! Functional checks never register a worktree or create a ref in the source.
//! A fresh, private clone and data directory belong to each invocation.
use crate::{
    SqliteJournal,
    candidate::{check_command, prepare_copy, prepare_output},
    coordination, git, parallel,
};
use axiom_engine::{
    catalog::Repository,
    clarification::ProjectId,
    defects::{Error, Observation, Outcome, Probe, Receipt, Report, Source},
    ids::{DefectId, OperationId, RunId},
    implementation::TestCommand,
    parallel::{Pin, Resources},
};
use sqlx::{Row, SqliteConnection};
use std::path::Path;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

async fn permitted(db: &mut SqliteConnection, probe: &Probe) -> Result<(), Error> {
    let saved: Option<String> =
        sqlx::query_scalar("SELECT repositories FROM projects WHERE id=? AND archived=0")
            .bind(probe.project.to_string())
            .fetch_optional(&mut *db)
            .await
            .map_err(storage)?;
    let repos: Vec<Repository> =
        serde_json::from_str(&saved.ok_or(Error::Stale)?).map_err(storage)?;
    if !repos.contains(&probe.repository)
        || !probe
            .repository
            .registration
            .checks
            .contains(&probe.command)
        || coordination::paused(db).await.map_err(storage)?
    {
        return Err(Error::Denied);
    }
    Ok(())
}

async fn execute(root: &Path, pin: &Pin, command: &TestCommand) -> Result<Receipt, Error> {
    let repository = pin.path().map_err(|_| Error::Denied)?;
    let (source, root) = git::checkout_paths(repository, root)
        .await
        .map_err(|_| Error::Denied)?;
    if source != repository || root.starts_with(repository) {
        return Err(Error::Denied);
    }
    let mut run = pin
        .writer(&root, pin.base.clone())
        .map_err(|_| Error::Invalid)?;
    // Clone the registered branch directly, without a worker branch or a remote.
    run.branch.clone_from(&pin.repository.registration.base);
    let resources = Resources::for_run(&run, None);
    prepare_output(&resources)
        .await
        .map_err(|_| Error::Unavailable)?;
    let result = async {
        prepare_copy(&run, pin.base.as_str())
            .await
            .map_err(|_| Error::Stale)?;
        let evidence = check_command(&run, &pin.base, command, &resources, None)
            .await
            .map_err(|_| Error::Uncertain)?;
        Ok(Receipt {
            exit: evidence.exit,
            output: evidence.output,
            duration_ms: evidence.duration_ms,
            changed: evidence.checkout_changed,
        })
    }
    .await;
    // Never delete an unconfirmed child's working directory. Reap only
    // directories allocated by this invocation, never an existing clone.
    if result.is_ok() {
        for dir in [run.check_path(), resources.output] {
            tokio::fs::remove_dir_all(dir)
                .await
                .map_err(|_| Error::Unavailable)?;
        }
    }
    result
}

impl SqliteJournal {
    /// The classifier belongs to the workflow, never the IPC caller. A second
    /// check gets its own intent. Neither intent grants replay after restart.
    pub async fn probe(
        &self,
        profile: &Path,
        probe: Probe,
        classify: impl Fn(&Probe, &[Receipt]) -> (Outcome, Option<Report>),
    ) -> Result<Observation, Error> {
        if let Source::Reported {
            report,
            failure_line,
        } = &probe.source
            && (!report.valid()
                || failure_line.trim().is_empty()
                || failure_line.len() > 4096
                || failure_line.contains(['\n', '\r', '\0']))
        {
            return Err(Error::Invalid);
        }
        let command = TestCommand::parse(&probe.command).map_err(|_| Error::Invalid)?;
        permitted(&mut *self.pool.acquire().await.map_err(storage)?, &probe).await?;
        let pin = parallel::pin(&probe.repository)
            .await
            .map_err(|_| Error::Unavailable)?;
        if profile.starts_with(pin.path().map_err(|_| Error::Denied)?) {
            return Err(Error::Denied);
        }
        let operation = OperationId::new();
        let mut receipts = vec![];
        let (outcome, report) = loop {
            let attempt = receipts.len() + 1;
            let mut tx = self
                .pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(storage)?;
            permitted(&mut tx, &probe).await?;
            if attempt == 1 {
                sqlx::query("INSERT INTO functional_probes(operation,project_id,repository_id,base,probe) VALUES(?,?,?,?,?)")
                    .bind(operation.to_string()).bind(probe.project.to_string())
                    .bind(probe.repository.id.to_string()).bind(pin.base.to_string())
                    .bind(serde_json::to_string(&probe).map_err(storage)?)
                    .execute(&mut *tx).await.map_err(storage)?;
            }
            sqlx::query("INSERT INTO functional_checks(operation,attempt) VALUES(?,?)")
                .bind(operation.to_string())
                .bind(attempt as i64)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
            tx.commit().await.map_err(storage)?;
            let root = crate::worktree_root(profile)
                .await
                .map_err(|_| Error::Unavailable)?;
            let receipt = execute(&root, &pin, &command).await?;
            sqlx::query("UPDATE functional_checks SET receipt=? WHERE operation=? AND attempt=? AND receipt IS NULL")
                .bind(serde_json::to_string(&receipt).map_err(storage)?)
                .bind(operation.to_string()).bind(attempt as i64)
                .execute(&self.pool).await.map_err(storage)?;
            receipts.push(receipt);
            if parallel::pin(&probe.repository).await.as_ref() != Ok(&pin) {
                return Err(Error::Stale);
            }
            let result = classify(&probe, &receipts);
            if result.0 != Outcome::Confirmed || attempt == 2 {
                break result;
            }
        };
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let defect = if outcome == Outcome::Confirmed {
            let report = report
                .as_ref()
                .filter(|r| r.valid())
                .ok_or(Error::Invalid)?;
            if receipts.len() != 2 || receipts.iter().any(|r| r.exit != Some(1) || r.changed) {
                return Err(Error::Invalid);
            }
            let key = DefectId::new();
            sqlx::query("INSERT OR IGNORE INTO functional_defects VALUES(?,?,?,?)")
                .bind(key.to_string())
                .bind(probe.project.to_string())
                .bind(probe.repository.id.to_string())
                .bind(&report.scenario)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
            let saved: String = sqlx::query_scalar("SELECT defect_id FROM functional_defects WHERE project_id=? AND repository_id=? AND scenario=?")
                .bind(probe.project.to_string()).bind(probe.repository.id.to_string())
                .bind(&report.scenario).fetch_one(&mut *tx).await.map_err(storage)?;
            Some(DefectId::parse(&saved).map_err(storage)?)
        } else {
            None
        };
        sqlx::query(
            "INSERT INTO functional_results(operation,outcome,report,defect_id) VALUES(?,?,?,?)",
        )
        .bind(operation.to_string())
        .bind(serde_json::to_string(&outcome).map_err(storage)?)
        .bind(
            report
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(storage)?,
        )
        .bind(defect.map(|id| id.to_string()))
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(Observation {
            operation,
            probe,
            base: pin.base,
            receipts,
            outcome,
            report,
            defect,
            repair: None,
        })
    }

    /// Retain incomplete observations without conferring a new launch.
    pub async fn observations(&self, project: ProjectId) -> Result<Vec<Observation>, Error> {
        let rows = sqlx::query(
            "SELECT p.operation,p.probe,p.base,r.outcome,r.report,r.defect_id,l.run_id,
              (SELECT json_group_array(json(receipt) ORDER BY attempt) FROM functional_checks c
               WHERE c.operation=p.operation AND receipt IS NOT NULL) AS receipts
             FROM functional_probes p LEFT JOIN functional_results r USING(operation)
             LEFT JOIN functional_repairs l ON r.defect_id=l.defect_id
             WHERE p.project_id=? ORDER BY p.rowid DESC",
        )
        .bind(project.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.into_iter()
            .map(|row| {
                let field = |key: &str| row.try_get::<Option<String>, _>(key).map_err(storage);
                let required = |key: &str| field(key)?.ok_or(Error::Storage);
                let probe: Probe = serde_json::from_str(&required("probe")?).map_err(storage)?;
                let report = field("report")?
                    .map(|s| serde_json::from_str(&s))
                    .transpose()
                    .map_err(storage)?
                    .or_else(|| match &probe.source {
                        Source::Reported { report, .. } => Some(*report.clone()),
                        Source::Journey => None,
                    });
                Ok(Observation {
                    operation: OperationId::parse(&required("operation")?).map_err(storage)?,
                    probe,
                    base: required("base")?.try_into().map_err(storage)?,
                    receipts: serde_json::from_str(&required("receipts")?).map_err(storage)?,
                    outcome: field("outcome")?
                        .map(|s| serde_json::from_str(&s))
                        .transpose()
                        .map_err(storage)?
                        .unwrap_or(Outcome::Inconclusive),
                    report,
                    defect: field("defect_id")?
                        .map(|id| DefectId::parse(&id))
                        .transpose()
                        .map_err(storage)?,
                    repair: field("run_id")?
                        .map(|id| RunId::parse(&id))
                        .transpose()
                        .map_err(storage)?,
                })
            })
            .collect()
    }
}
