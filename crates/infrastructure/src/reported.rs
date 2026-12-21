//! Re-read the immutable observation from the journal. An IPC request can
//! select a report and a write prefix, never supply its own proof or plan.
use crate::{SqliteJournal, coordination, parallel, planning};
use axiom_engine::{
    clarification::ProjectId,
    defects::{Error, Impact, Observation, Outcome, Probe, Promotion, Source},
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
        if !matches!(row.probe.source, Source::Reported { .. }) {
            return Err(Error::Denied);
        }
        Ok(self
            .create_repair(&[row], write, false, Impact::Routine, None)
            .await?
            .input
            .run)
    }

    pub async fn promote(&self, request: &Promotion) -> Result<Generation, Error> {
        self.promote_at(request, None).await
    }

    /// Compare the actual settings used to construct the plan to the
    /// snapshot shown when extended consent was given. Persist rechecks it
    /// under the same lock that consumes the one-time overrides.
    pub async fn promote_at(
        &self,
        request: &Promotion,
        consent: Option<&axiom_engine::settings::EffectiveSettings>,
    ) -> Result<Generation, Error> {
        if !request.valid() {
            return Err(Error::Invalid);
        }
        let mut rows = Vec::with_capacity(request.operations.len());
        for &operation in &request.operations {
            rows.push(self.observation(request.project, operation).await?);
        }
        self.create_repair(
            &rows,
            request.write.clone(),
            request.automatic,
            request.impact,
            consent,
        )
        .await
    }

    async fn create_repair(
        &self,
        rows: &[Observation],
        write: String,
        automatic: bool,
        impact: Impact,
        consent: Option<&axiom_engine::settings::EffectiveSettings>,
    ) -> Result<Generation, Error> {
        let row = rows.first().ok_or(Error::Invalid)?;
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
        if consent.is_some_and(|expected| expected != &settings || !automatic) {
            return Err(Error::Stale);
        }
        let plan = Generation::repair_plan(project, rows, write, settings, automatic, impact)?;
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
        self.record_input(&mut tx, run).await.map_err(storage)?;
        // A competing rescan, earlier promotion or interruption invalidates
        // the entire request. Dropping this transaction also restores overrides.
        for row in rows {
            let defect = row.defect.ok_or(Error::Denied)?;
            let link=sqlx::query(
                "INSERT INTO functional_repairs(defect_id,operation,run_id)
                 SELECT r.defect_id,r.operation,? FROM functional_results r
                 JOIN functional_probes p USING(operation)
                 WHERE r.operation=? AND r.defect_id=? AND NOT EXISTS (
                     SELECT 1 FROM functional_probes newer
                     LEFT JOIN functional_results result ON result.operation=newer.operation
                     WHERE newer.project_id=p.project_id AND newer.repository_id=p.repository_id
                       AND newer.rowid>p.rowid AND (result.defect_id=r.defect_id OR
                        (newer.base=p.base AND json_extract(newer.probe,'$.command')=json_extract(p.probe,'$.command')
                         AND (json_extract(newer.probe,'$.source')='Journey'
                              OR json_extract(newer.probe,'$.source.Reported.report.scenario')=json_extract(r.report,'$.scenario') COLLATE NOCASE))))
                 ON CONFLICT(defect_id) DO NOTHING")
                .bind(run.to_string()).bind(row.operation.to_string()).bind(defect.to_string())
                .execute(&mut *tx).await.map_err(storage)?;
            if link.rows_affected() != 1 {
                return Err(Error::Stale);
            }
        }
        tx.commit().await.map_err(storage)?;
        Ok(plan)
    }
}

impl SqliteJournal {
    /// Read all three journals in one snapshot. A historical review never
    /// certifies a different schedule sequence or a different selection.
    pub async fn repair_state(
        &self,
        run: RunId,
        operation: OperationId,
    ) -> Result<axiom_engine::defects::RepairState, Error> {
        use axiom_engine::{
            defects::RepairState as State,
            history::Status,
            planning::review::Disposition,
            scheduler::{Schedule, State as RunState},
        };
        let mut tx = self.pool.begin().await.map_err(storage)?;
        type Snapshot = (
            String,
            Option<String>,
            Option<String>,
            bool,
            Option<String>,
            bool,
        );
        let row: Snapshot = sqlx::query_as(
            "SELECT p.state, s.state, r.state, l.operation=?1,
              (SELECT n.target FROM visible_recovery_notices n WHERE n.terminal=0
               AND (json_extract(n.target,'$.Worker[0]')=?2 OR json_extract(n.target,'$.Review[0]')=?2) LIMIT 1),
              coalesce(json_extract(s.state,'$.tasks[0].attempts')=0,0)
              FROM planning p JOIN functional_repairs l ON l.run_id=p.run_id
              JOIN functional_results f ON f.defect_id=l.defect_id AND f.operation=?1
              LEFT JOIN current_schedules s ON s.run_id=p.run_id
              LEFT JOIN current_reviews r ON r.run_id=s.run_id AND r.schedule_sequence=s.sequence
              WHERE p.run_id=?2 ORDER BY p.sequence DESC LIMIT 1")
            .bind(operation.to_string()).bind(run.to_string()).fetch_one(&mut *tx).await.map_err(storage)?;
        let (_, _, _, _, _, awaiting_first_attempt) = &row;
        let limits = if *awaiting_first_attempt {
            Some(
                crate::inspection::Limits::read(&mut tx, run)
                    .await
                    .map_err(storage)?,
            )
        } else {
            None
        };
        tx.commit().await.map_err(storage)?;
        tokio::task::spawn_blocking(move || {
            let (plan, schedule, review, current, notice, _) = row;
            use crate::recovery::Target;
            if let Some(target) = notice {
                match serde_json::from_str(&target).map_err(storage)? {
                    Target::Worker(_, op) | Target::Review(_, op) => {
                        return Ok(State::Reconcile(op));
                    }
                    _ => return Err(Error::Storage),
                }
            }
            let Some(schedule) = schedule else {
                let g: Generation = serde_json::from_str(&plan).map_err(storage)?;
                return Ok(
                    if g.plan()
                        .is_some_and(|p| p.disposition == Disposition::Awaiting)
                    {
                        State::Approval
                    } else {
                        State::NeedsAction
                    },
                );
            };
            let s: Schedule = serde_json::from_str(&schedule).map_err(storage)?;
            if s.state != RunState::Running {
                return Ok(State::NeedsAction);
            }
            Ok(match s.status() {
                Status::Failed => State::NeedsAction,
                Status::Active => s
                    .tasks
                    .iter()
                    .find_map(|task| match &task.state {
                        axiom_engine::scheduler::TaskState::Active(lease)
                            if lease.unknown || lease.cancel_requested =>
                        {
                            Some(State::Reconcile(lease.operation))
                        }
                        _ => None,
                    })
                    .unwrap_or(State::Running),
                Status::Waiting => {
                    if let Some(limits) = limits {
                        let g: Generation = serde_json::from_str(&plan).map_err(storage)?;
                        if let Some(revision) =
                            crate::scheduler::initial_repair_revision(&g, &s).map_err(storage)?
                            && !limits.permits_automatic_repair(revision)
                        {
                            return Ok(State::NeedsAction);
                        }
                    }
                    State::Queued
                }
                Status::Finished => {
                    let Some(review) = review else {
                        return Ok(State::NeedsAction);
                    };
                    let r: crate::inspection::Review =
                        serde_json::from_str(&review).map_err(storage)?;
                    let candidate = r.candidate();
                    if candidate.run != run || candidate.sequence != s.sequence {
                        return Err(Error::Storage);
                    }
                    if r.stage == crate::inspection::Stage::Launching {
                        State::Reconcile(r.job.id)
                    } else if r.pending() {
                        State::Reviewing
                    } else if !current {
                        State::Historical
                    } else if r.clear()
                        && candidate.vector.len() == 1
                        && candidate
                            .changes
                            .values()
                            .any(|change| !change.diff.is_empty())
                    {
                        State::Verified(
                            candidate
                                .vector
                                .values()
                                .next()
                                .ok_or(Error::Storage)?
                                .clone(),
                        )
                    } else {
                        State::NeedsAction
                    }
                }
            })
        })
        .await
        .map_err(storage)?
    }
}
