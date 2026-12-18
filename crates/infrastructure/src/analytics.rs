//! Project-owned analytics. Only edits to the operator's active-time entry
//! write rows. Querying the report never reads a checkout or contacts T3.
use crate::SqliteJournal;
use axiom_engine::{
    analytics::{ActiveTime, Error, Method, Report, Run, Work},
    clarification::ProjectId,
    history::Status,
    ids::RunId,
};

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    pub async fn save_active_time(
        &self,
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
        let result=sqlx::query(
            "INSERT INTO active_time(run_id,revision,seconds,method)
             SELECT ?1,?2,?3,?4 WHERE ?2=1+(SELECT coalesce(max(revision),0) FROM active_time WHERE run_id=?1)"
        ).bind(key).bind(revision).bind(seconds).bind(method).execute(&mut *tx).await.map_err(storage)?;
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
            String,
            String,
            Option<i64>,
            Option<i64>,
            i64,
            Option<i64>,
            Option<String>,
        );
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let rows:Vec<Row>=sqlx::query_as(
            "SELECT substr(r.run_id,-36),json_quote(json_extract(q.intent,'$.workflow')),
                CASE WHEN EXISTS(SELECT 1 FROM active_reviews WHERE run_id=r.run_id)
                        OR EXISTS(SELECT 1 FROM active_publications WHERE run_id=r.run_id)
                     THEN json_quote('Active') ELSE coalesce(s.status,p.status) END,
                unixepoch('now')-unixepoch(r.created),
                unixepoch(CASE json_extract(q.intent,'$.workflow')
                    WHEN 'Planning' THEN (SELECT max(recorded_at) FROM (
                        SELECT recorded_at FROM planning WHERE run_id=substr(r.run_id,-36) AND sequence=p.revision
                        UNION ALL SELECT s.recorded_at
                        UNION ALL SELECT recorded_at FROM current_reviews WHERE run_id=r.run_id
                        UNION ALL SELECT recorded_at FROM current_publications WHERE run_id=r.run_id
                        UNION ALL SELECT a.recorded_at FROM budget_answers a JOIN budget_decisions d ON d.id=a.decision WHERE d.run_id=r.run_id
                    ))
                    WHEN 'Implementation' THEN (SELECT recorded_at FROM features WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
                    WHEN 'Clarification' THEN (SELECT recorded_at FROM clarifications WHERE revision=p.revision AND json_extract(state,'$.id')=substr(r.run_id,-36))
                END)-unixepoch(r.created),
                coalesce(t.revision,0), t.seconds, t.method
             FROM runs r JOIN requests q USING(request_id) JOIN progress p USING(run_id)
             LEFT JOIN current_schedules s USING(run_id)
             LEFT JOIN active_time t ON t.run_id=r.run_id AND t.revision=(SELECT max(revision) FROM active_time WHERE run_id=r.run_id)
             WHERE q.project_id=? AND p.revision=(SELECT max(revision) FROM progress WHERE run_id=r.run_id)
             ORDER BY r.created DESC,r.rowid DESC"
        ).bind(project.to_string()).fetch_all(&mut *tx).await.map_err(storage)?;
        let mut report = Report::default();
        for (id, workflow, status, now, last, revision, seconds, method) in rows {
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
            let elapsed_secs = if status == Status::Active { now } else { last }
                .and_then(|n| u64::try_from(n).ok());
            let run = Run {
                run: RunId::parse(&id).map_err(storage)?,
                workflow: serde_json::from_str(&workflow).map_err(storage)?,
                status,
                elapsed_secs,
                work: Work { revision, active },
                interventions: 0,
                approvals: 0,
                retries: 0,
                fixes: 0,
                checks_passed: 0,
                checks_failed: 0,
                accepted: None,
                providers: Vec::new(),
            };
            report.runs.push(run);
        }
        tx.commit().await.map_err(storage)?;
        Ok(report)
    }
}
