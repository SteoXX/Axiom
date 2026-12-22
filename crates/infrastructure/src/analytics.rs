//! Project-owned analytics. Accepted commands are journaled separately.
//! Querying the report never reads a checkout or contacts T3.
mod inputs;
mod starts;
use crate::SqliteJournal;
use axiom_engine::{
    analytics::{ActiveTime, Error, Method, Provider, Report, Run, Usage, Work},
    clarification::ProjectId,
    ids::{RequestId, RunId},
    settings::EffectiveSettings,
};
pub(crate) use inputs::Receipt;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    pub async fn save_active_time(
        &self,
        command: RequestId,
        project: ProjectId,
        run: RunId,
        work: Work,
    ) -> Result<Work, Error> {
        let revision = work
            .revision
            .checked_add(1)
            .filter(|n| *n > 0)
            .ok_or(Error::Invalid)?;
        let seconds = work
            .active
            .map(|t| i64::try_from(t.seconds))
            .transpose()
            .map_err(|_| Error::Invalid)?;
        let method = work.active.map(|t| match t.method {
            Method::Measured => "Measured",
            Method::Estimated => "Estimated",
        });
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        // Pre-index journals may have prefixed keys. An ambiguous public ID
        // cannot authorize editing either row.
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT r.run_id FROM runs r JOIN requests q USING(request_id)
             JOIN projects p ON p.id=q.project_id
             WHERE p.archived=0 AND p.id=? AND substr(r.run_id,-36)=? LIMIT 2",
        )
        .bind(project.to_string())
        .bind(run.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(storage)?;
        let [key] = keys.as_slice() else {
            return Err(Error::Missing);
        };
        let result = sqlx::query(
            "INSERT INTO active_time(run_id,revision,seconds,method,command_id)
             SELECT ?1,?2,?3,?4,?5 WHERE ?2=1+(
                 SELECT coalesce(max(revision),0) FROM active_time WHERE run_id=?1)
             ON CONFLICT(command_id) DO NOTHING",
        )
        .bind(key)
        .bind(revision)
        .bind(seconds)
        .bind(method)
        .bind(command.to_string())
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        tx.commit().await.map_err(storage)?;
        Ok(Work { revision, ..work })
    }
}

impl SqliteJournal {
    /// Resolve owners through the original request rather than the current
    /// catalog path. Read all projections from one consistent snapshot.
    pub async fn analytics(&self, project: ProjectId) -> Result<Report, Error> {
        type Row = (
            String,
            bool,
            Option<String>,
            Option<String>,
            String,
            String,
            Option<i64>,
            Option<i64>,
            i64,
            Option<i64>,
            Option<String>,
        );
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT r.run_id,q.request_id LIKE 'legacy/%',json_extract(q.intent,'$.id'),j.settings,r.workflow,r.status,
                    r.live_seconds,r.last_seconds,coalesce(t.revision,0),t.seconds,t.method
             FROM run_durations r JOIN runs j USING(run_id) JOIN requests q USING(request_id)
             LEFT JOIN active_time t ON t.run_id=r.run_id AND t.revision=(
                 SELECT max(revision) FROM active_time WHERE run_id=r.run_id)
             WHERE r.project_id=? ORDER BY r.created DESC,r.ordinal DESC",
        )
        .bind(project.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(storage)?;
        let mut inputs = inputs::read(&mut tx, project).await?;
        let rows_count = rows.len();
        let mut report = Report::default();
        let mut keys = Vec::with_capacity(rows_count);
        let mut settings = std::collections::BTreeMap::<String, EffectiveSettings>::new();
        for (
            key,
            request_alias,
            request,
            frozen,
            workflow,
            status,
            now,
            last,
            revision,
            seconds,
            method,
        ) in rows
        {
            let id = key
                .get(key.len().saturating_sub(36)..)
                .ok_or(Error::Storage)?;
            if let Some(frozen) = frozen {
                settings.insert(key.clone(), serde_json::from_str(&frozen).map_err(storage)?);
            }
            let status = serde_json::from_str(&status).map_err(storage)?;
            let active = match (seconds, method.as_deref()) {
                (Some(n), Some(m)) => Some(ActiveTime {
                    seconds: n.try_into().map_err(storage)?,
                    method: match m {
                        "Measured" => Method::Measured,
                        "Estimated" => Method::Estimated,
                        _ => return Err(Error::Storage),
                    },
                }),
                (None, None) => None,
                _ => return Err(Error::Storage),
            };
            let elapsed_secs = crate::timeline::elapsed_secs(status, now, last);
            let run = Run {
                run: RunId::parse(id).map_err(storage)?,
                request_alias,
                request: request
                    .as_deref()
                    .map(RequestId::parse)
                    .transpose()
                    .map_err(storage)?,
                workflow: serde_json::from_str(&workflow).map_err(storage)?,
                status,
                elapsed_secs,
                work: Work { revision, active },
                inputs: inputs.remove(id),
                interventions: 0,
                approvals: 0,
                retries: 0,
                fixes: 0,
                checks_passed: 0,
                checks_failed: 0,
                accepted: None,
                providers: Vec::new(),
                starts: Vec::new(),
                budget: Default::default(),
            };
            keys.push(key);
            report.runs.push(run);
        }
        {
            let mut by_key: std::collections::BTreeMap<_, _> =
                keys.iter().zip(&mut report.runs).collect();
            for (key, usage, mut start) in starts::read(&mut tx, project).await? {
                let row = by_key.get_mut(&key).ok_or(Error::Storage)?;
                if let Some(frozen) = settings.get(&key) {
                    starts::agent(&mut start, frozen);
                }
                usage.include(&mut row.providers);
                row.starts.push(start);
            }
        }
        let mut by_id = report
            .runs
            .iter_mut()
            .map(|r| (r.run.to_string(), r))
            .collect::<std::collections::BTreeMap<_, _>>();
        if by_id.len() != rows_count {
            return Err(Error::Storage);
        }
        let checks: Vec<(String, i64, i64)> = sqlx::query_as(include_str!("analytics/checks.sql"))
            .bind(project.to_string())
            .fetch_all(&mut *tx)
            .await
            .map_err(storage)?;
        for (id, passed, failed) in checks {
            let run = by_id.get_mut(&id).ok_or(Error::Storage)?;
            run.checks_passed = passed.try_into().map_err(storage)?;
            run.checks_failed = failed.try_into().map_err(storage)?;
        }
        let actions: Vec<(String, i64, i64, i64, i64)> =
            sqlx::query_as(include_str!("analytics/controls.sql"))
                .bind(project.to_string())
                .fetch_all(&mut *tx)
                .await
                .map_err(storage)?;
        for (id, interventions, approvals, retries, fixes) in actions {
            let run = by_id.get_mut(&id).ok_or(Error::Storage)?;
            run.interventions = interventions.try_into().map_err(storage)?;
            run.approvals = approvals.try_into().map_err(storage)?;
            run.retries = retries.try_into().map_err(storage)?;
            run.fixes = fixes.try_into().map_err(storage)?;
        }
        for (run, key) in report.runs.iter_mut().zip(keys) {
            let policy = crate::history::run_limits_for_key(&mut tx, &key)
                .await
                .map_err(storage)?
                .ai;
            run.budget = crate::ai_usage::budget(&mut tx, &key, policy, &run.starts)
                .await
                .map_err(storage)?;
            if let Some(inputs) = run.inputs {
                run.interventions = inputs.interventions;
                run.approvals = inputs.policy_approvals;
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(report)
    }
}
