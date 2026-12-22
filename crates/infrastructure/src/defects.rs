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
    feature::{self, Run},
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
    if !probe
        .repository
        .registration
        .checks
        .contains(&probe.command)
    {
        return Err(Error::Denied);
    }
    registered(db, probe).await
}

pub(super) async fn registered(db: &mut SqliteConnection, probe: &Probe) -> Result<(), Error> {
    let saved: Option<String> =
        sqlx::query_scalar("SELECT repositories FROM projects WHERE id=? AND archived=0")
            .bind(probe.project.to_string())
            .fetch_optional(&mut *db)
            .await
            .map_err(storage)?;
    let repos: Vec<Repository> =
        serde_json::from_str(&saved.ok_or(Error::Stale)?).map_err(storage)?;
    if !repos.contains(&probe.repository) || coordination::paused(db).await.map_err(storage)? {
        return Err(Error::Denied);
    }
    Ok(())
}

pub(super) async fn record_probe(
    db: &mut SqliteConnection,
    operation: OperationId,
    pin: &Pin,
    probe: &Probe,
) -> Result<(), Error> {
    sqlx::query("INSERT INTO functional_probes(operation,project_id,repository_id,base,probe) VALUES(?,?,?,?,?)")
                    .bind(operation.to_string()).bind(probe.project.to_string())
                    .bind(probe.repository.id.to_string()).bind(pin.base.to_string())
                    .bind(serde_json::to_string(&probe).map_err(storage)?)
                    .execute(&mut *db).await.map_err(storage)?;
    Ok(())
}

async fn prepare_run(profile: &Path, pin: &Pin) -> Result<Run, Error> {
    let root = crate::worktree_root(profile)
        .await
        .map_err(|_| Error::Unavailable)?;
    let repository = pin.path().map_err(|_| Error::Denied)?;
    let (source, root) = git::checkout_paths(repository, &root)
        .await
        .map_err(|_| Error::Denied)?;
    if source != repository || root.starts_with(repository) {
        return Err(Error::Denied);
    }
    let mut run = pin
        .writer(&root.join(OperationId::new().to_string()), pin.base.clone())
        .map_err(|_| Error::Invalid)?;
    // Clone the registered branch directly, without a worker branch or a remote.
    run.branch.clone_from(&pin.repository.registration.base);
    Ok(run)
}

// Create a fresh parent exclusively, so even a partial clone is ours to reap.
// Check paths recovered from storage are display-only and never deleted here.
async fn execute(
    run: &Run,
    resources: &Resources,
    pin: &Pin,
    command: &TestCommand,
    key: &str,
) -> Result<Receipt, Error> {
    let dir = run.path.parent().ok_or(Error::Invalid)?;
    tokio::fs::create_dir(dir)
        .await
        .map_err(|_| Error::Unavailable)?;
    let result = async {
        prepare_output(resources)
            .await
            .map_err(|_| Error::Unavailable)?;
        prepare_copy(run, pin.base.as_str())
            .await
            .map_err(|err| match err {
                feature::Error::Uncertain => Error::Uncertain,
                _ => Error::Stale,
            })?;
        let evidence = check_command(
            run,
            &pin.base,
            command,
            resources,
            None,
            pin.repository
                .registration
                .profile
                .as_ref()
                .map(|p| (p, key)),
        )
        .await
        .map_err(|err| match err {
            feature::Error::TestUnavailable => Error::Unavailable,
            _ => Error::Uncertain,
        })?;
        Ok(Receipt {
            exit: evidence.exit,
            output: evidence.output,
            duration_ms: evidence.duration_ms,
            changed: evidence.checkout_changed,
        })
    }
    .await;
    if !matches!(result, Err(Error::Uncertain)) {
        tokio::fs::remove_dir_all(dir)
            .await
            .map_err(|_| Error::Uncertain)?;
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
                || (!failure_line.is_empty() && failure_line.trim().is_empty())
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
            let run = prepare_run(profile, &pin).await?;
            let resources = Resources::for_run(&run, None);
            let mut tx = self
                .pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(storage)?;
            permitted(&mut tx, &probe).await?;
            if attempt == 1 {
                record_probe(&mut tx, operation, &pin, &probe).await?;
            }
            sqlx::query("INSERT INTO functional_checks(operation,attempt,owner,checkout,output) VALUES(?,?,?,?,?)")
                .bind(operation.to_string())
                .bind(attempt as i64)
                .bind(self.instance.to_string())
                .bind(run.check_path().to_str().ok_or(Error::Invalid)?)
                .bind(resources.output.to_str().ok_or(Error::Invalid)?)
                .execute(&mut *tx)
                .await
                .map_err(storage)?;
            tx.commit().await.map_err(storage)?;
            let result = execute(&run, &resources, &pin, &command, &probe.command).await;
            let receipt = result
                .as_ref()
                .ok()
                .map(serde_json::to_string)
                .transpose()
                .map_err(storage)?;
            // No owner after a normal return. Only uncertain completion still
            // requires explicit confirmation that the original child exited.
            let updated = sqlx::query(
                "UPDATE functional_checks SET receipt=?,closed=?,owner=NULL
                WHERE operation=? AND attempt=? AND receipt IS NULL AND closed=0 AND owner=?",
            )
            .bind(receipt)
            .bind(!matches!(result, Err(Error::Uncertain)))
            .bind(operation.to_string())
            .bind(attempt as i64)
            .bind(self.instance.to_string())
            .execute(&self.pool)
            .await
            .map_err(storage)?;
            if updated.rows_affected() != 1 {
                return Err(Error::Stale);
            }
            receipts.push(result?);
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
            let verified = match &probe.source {
                Source::Reported { .. } => probe.classify_report(&receipts),
                Source::Journey => axiom_engine::journeys::classify(&probe, &receipts),
            };
            if receipts.len() != 2 || verified != (Outcome::Confirmed, Some(report.clone())) {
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
            pending: None,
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

    /// The user verified process exit. Relinquish this one lost attempt,
    /// without inventing evidence, deleting directories or launching a retry.
    pub async fn acknowledge_check(
        &self,
        project: ProjectId,
        operation: OperationId,
        attempt: u8,
    ) -> Result<(), Error> {
        let result = sqlx::query(
            "UPDATE functional_checks SET closed=1
            WHERE operation=? AND attempt=? AND receipt IS NULL AND closed=0 AND owner IS NOT ?
              AND EXISTS(SELECT 1 FROM functional_probes p
                         WHERE p.operation=functional_checks.operation AND p.project_id=?)",
        )
        .bind(operation.to_string())
        .bind(i64::from(attempt))
        .bind(self.instance.to_string())
        .bind(project.to_string())
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        if result.rows_affected() == 1 {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }

    /// Full observations for offline inspection. The desktop uses the bounded
    /// projection below. Never authorize a repair from a display projection.
    pub async fn observations(&self, project: ProjectId) -> Result<Vec<Observation>, Error> {
        self.read_observations(project, None).await
    }

    pub async fn observation(
        &self,
        project: ProjectId,
        operation: OperationId,
    ) -> Result<Observation, Error> {
        self.read_observations(project, Some(operation))
            .await?
            .pop()
            .ok_or(Error::Stale)
    }

    async fn read_observations(
        &self,
        project: ProjectId,
        operation: Option<OperationId>,
    ) -> Result<Vec<Observation>, Error> {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new("SELECT ");
        query
            .push(FIELDS)
            .push(
                ",
              (SELECT json_group_array(json(receipt) ORDER BY attempt) FROM functional_checks c
               WHERE c.operation=p.operation AND receipt IS NOT NULL) AS receipts
             FROM functional_probes p LEFT JOIN functional_results r USING(operation)
             LEFT JOIN functional_repairs l ON r.defect_id=l.defect_id
             WHERE p.project_id=",
            )
            .push_bind(project.to_string());
        if let Some(operation) = operation {
            query
                .push(" AND p.operation=")
                .push_bind(operation.to_string());
        }
        let rows = query
            .push(" ORDER BY p.rowid DESC")
            .build()
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        tokio::task::spawn_blocking(move || rows.iter().map(decode).collect())
            .await
            .map_err(storage)?
    }

    /// Page one row per confirmed defect and one per independent observation.
    /// A drill-down is bounded too, and anchored to the displayed head.
    pub async fn observation_page(
        &self,
        project: ProjectId,
        page: usize,
        earlier: Option<(DefectId, OperationId)>,
    ) -> Result<ObservationPage, Error> {
        const LIMIT: usize = 12;
        let offset = i64::try_from(page.checked_mul(LIMIT).ok_or(Error::Invalid)?)
            .map_err(|_| Error::Invalid)?;
        let mut sql = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "WITH grouped AS (
               SELECT MAX(p.rowid) AS latest, COUNT(*) AS members, r.defect_id
               FROM functional_probes p LEFT JOIN functional_results r USING(operation)
               WHERE p.project_id=?1 AND (?2 IS NULL OR (r.defect_id=?2 AND p.rowid < (
                   SELECT h.rowid FROM functional_probes h JOIN functional_results f USING(operation)
                   WHERE h.operation=?3 AND h.project_id=?1 AND f.defect_id=?2)))
               GROUP BY CASE WHEN ?2 IS NULL THEN coalesce(r.defect_id,p.rowid) ELSE p.rowid END
             ), selected AS (
               SELECT latest,members,COUNT(*) OVER() AS groups_total,
                 SUM(members) OVER() AS total, COUNT(defect_id) OVER() AS confirmed
               FROM grouped ORDER BY latest DESC LIMIT ?4 OFFSET ?5
             )
             SELECT ");
        sql.push(FIELDS).push(",s.members,s.groups_total,s.total,s.confirmed,
               (SELECT json_group_array(json_set(receipt,'$.output','') ORDER BY attempt)
                FROM functional_checks c WHERE c.operation=p.operation AND receipt IS NOT NULL) AS receipts
             FROM selected s JOIN functional_probes p ON p.rowid=s.latest
             LEFT JOIN functional_results r USING(operation)
             LEFT JOIN functional_repairs l ON r.defect_id=l.defect_id
             ORDER BY s.latest DESC"
        );
        let rows = sql
            .build()
            .bind(project.to_string())
            .bind(earlier.map(|(id, _)| id.to_string()))
            .bind(earlier.map(|(_, id)| id.to_string()))
            .bind(LIMIT as i64)
            .bind(offset)
            .fetch_all(&self.pool)
            .await
            .map_err(storage)?;
        tokio::task::spawn_blocking(move || {
            let Some(first) = rows.first() else {
                return Ok(ObservationPage::default());
            };
            let count = |row: &sqlx::sqlite::SqliteRow, field: &str| {
                usize::try_from(row.try_get::<i64, _>(field).map_err(storage)?).map_err(storage)
            };
            Ok(ObservationPage {
                pages: count(first, "groups_total")?.div_ceil(LIMIT),
                total: count(first, "total")?,
                confirmed: count(first, "confirmed")?,
                entries: rows
                    .iter()
                    .map(|row| Ok((decode(row)?, count(row, "members")?)))
                    .collect::<Result<_, Error>>()?,
            })
        })
        .await
        .map_err(storage)?
    }

    pub async fn check_output(
        &self,
        project: ProjectId,
        operation: OperationId,
        attempt: u8,
    ) -> Result<String, Error> {
        sqlx::query_scalar(
            "SELECT json_extract(c.receipt,'$.output') FROM functional_checks c
            JOIN functional_probes p USING(operation)
            WHERE p.project_id=? AND c.operation=? AND c.attempt=? AND c.receipt IS NOT NULL",
        )
        .bind(project.to_string())
        .bind(operation.to_string())
        .bind(i64::from(attempt))
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)
    }
}

/// Display only. Receipt outputs are intentionally absent in this projection.
#[derive(Default)]
pub struct ObservationPage {
    pub entries: Vec<(Observation, usize)>,
    pub total: usize,
    pub confirmed: usize,
    pub pages: usize,
}

const FIELDS: &str = "p.operation,p.probe,p.base,r.outcome,r.report,r.defect_id,l.run_id,
    (SELECT json_object('attempt',attempt,'owner',owner,'checkout',checkout,'output',output)
     FROM functional_checks c WHERE c.operation=p.operation AND c.receipt IS NULL AND c.closed=0
     ORDER BY attempt DESC LIMIT 1) AS pending";

fn decode(row: &sqlx::sqlite::SqliteRow) -> Result<Observation, Error> {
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
        pending: field("pending")?
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(storage)?,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{
        catalog::{Registration, Target},
        ids::RepositoryId,
    };
    #[tokio::test]
    async fn pages_bound_duplicates_and_withhold_receipt_output() {
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let project = ProjectId::parse("00000000-0000-4000-8000-000000000001").unwrap();
        let other = ProjectId::parse("00000000-0000-4000-8000-000000000002").unwrap();
        let repo = RepositoryId::new();
        let probe = Probe {
            project,
            repository: Repository {
                id: repo,
                registration: Registration {
                    profile: None,
                    target: Target::Local(dir.path().into()),
                    base: "main".into(),
                    checks: vec!["cart".into()],
                },
            },
            command: "cart".into(),
            source: Source::Journey,
        };
        let defect = DefectId::new();
        sqlx::query("INSERT INTO functional_defects VALUES(?,?,?,'cart')")
            .bind(defect.to_string())
            .bind(project.to_string())
            .bind(repo.to_string())
            .execute(&db.pool)
            .await
            .unwrap();
        let mut operations = Vec::new();
        for n in 0..28 {
            let operation = OperationId::new();
            operations.push(operation);
            sqlx::query("INSERT INTO functional_probes(operation,project_id,repository_id,base,probe) VALUES(?,?,?,?,?)")
                .bind(operation.to_string()).bind(project.to_string()).bind(repo.to_string())
                .bind("b".repeat(40)).bind(serde_json::to_string(&probe).unwrap())
                .execute(&db.pool).await.unwrap();
            if n >= 14 {
                sqlx::query(
                    "INSERT INTO functional_results(operation,outcome,defect_id) VALUES(?,?,?)",
                )
                .bind(operation.to_string())
                .bind(serde_json::to_string(&Outcome::Confirmed).unwrap())
                .bind(defect.to_string())
                .execute(&db.pool)
                .await
                .unwrap();
            }
        }
        let latest = *operations.last().unwrap();
        let receipt = Receipt {
            exit: Some(1),
            output: "private".repeat(4000),
            duration_ms: 19,
            changed: false,
        };
        sqlx::query("INSERT INTO functional_checks(operation,attempt,receipt) VALUES(?,1,?)")
            .bind(latest.to_string())
            .bind(serde_json::to_string(&receipt).unwrap())
            .execute(&db.pool)
            .await
            .unwrap();
        let page = db.observation_page(project, 0, None).await.unwrap();
        assert_eq!((page.total, page.confirmed, page.pages), (28, 1, 2));
        assert_eq!(page.entries.len(), 12);
        let (head, members) = &page.entries[0];
        assert_eq!((head.operation, *members), (latest, 14));
        assert_eq!(head.receipts[0].duration_ms, 19);
        assert!(head.receipts[0].output.is_empty());
        assert_eq!(
            db.observation_page(project, 1, None)
                .await
                .unwrap()
                .entries
                .len(),
            3
        );
        let older = db
            .observation_page(project, 1, Some((defect, latest)))
            .await
            .unwrap();
        assert_eq!(older.total, 13);
        assert_eq!(older.entries.len(), 1);
        assert_eq!(older.entries[0].0.operation, operations[14]);
        assert_eq!(db.observation(other, latest).await, Err(Error::Stale));
        assert_eq!(db.check_output(other, latest, 1).await, Err(Error::Stale));
        assert_eq!(
            db.check_output(project, latest, 1).await.unwrap(),
            receipt.output
        );
        assert_eq!(
            db.observation(project, latest).await.unwrap().receipts,
            [receipt]
        );
    }
}
