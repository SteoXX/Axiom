//! One opt-in follows the first local feature plan. A saved receipt never
//! reconstructs an owner. Only the accepting engine retains the scoped clone.
use crate::{SqliteJournal, scheduler};
use axiom_engine::{
    clarification::ProjectId,
    feature::Error,
    ids::{RequestId, RunId},
    planning::{self, Generation, review::Disposition},
    scheduler::Error as ScheduleError,
};
use sqlx::SqliteConnection;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
pub enum State {
    Planning,
    Executing,
    Reviewing,
    Stopped,
    Complete,
    Revoked,
}

impl State {
    pub fn active(self) -> bool {
        matches!(self, Self::Planning | Self::Executing | Self::Reviewing)
    }
}

/// Only a live continuation can admit queued tasks. This second check
/// covers owner loss and a disk error while persisting a terminal state.
pub(super) type Owners = Arc<Mutex<BTreeSet<(RunId, RequestId)>>>;

pub(super) struct Grant {
    owners: Owners,
    run: RunId,
    command: RequestId,
}

impl Drop for Grant {
    fn drop(&mut self) {
        self.retire();
    }
}

impl Grant {
    fn retire(&self) {
        self.owners
            .lock()
            .unwrap()
            .remove(&(self.run, self.command));
    }

    pub(super) fn live(&self) -> bool {
        self.owners
            .lock()
            .unwrap()
            .contains(&(self.run, self.command))
    }

    pub(super) async fn bind_verification(
        &self,
        db: &mut SqliteConnection,
        g: &Generation,
        origin: Option<axiom_engine::ids::OperationId>,
    ) -> Result<(), Error> {
        if self.run != g.input.run
            || self.live()
            || !g.plan().is_some_and(|p| {
                p.repair.is_some()
                    && (p.disposition == Disposition::Automatic
                        || (origin.is_some() && p.disposition == Disposition::Approved))
            })
        {
            return Err(Error::Stale);
        }
        let inserted = sqlx::query(
            "INSERT INTO feature_automation(run_id,command_id,state)
          VALUES(?,?,'Executing') ON CONFLICT DO NOTHING",
        )
        .bind(self.run.to_string())
        .bind(self.command.to_string())
        .execute(&mut *db)
        .await
        .map_err(|_| Error::Storage)?;
        if inserted.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        sqlx::query("INSERT INTO verification_grants(run_id,failed_operation) VALUES(?,?)")
            .bind(self.run.to_string())
            .bind(origin.map(|id| id.to_string()))
            .execute(db)
            .await
            .map_err(|_| Error::Storage)?;
        self.owners.lock().unwrap().insert((self.run, self.command));
        Ok(())
    }

    pub(super) async fn owns_verification(
        &self,
        db: &mut SqliteConnection,
        run: RunId,
    ) -> Result<bool, Error> {
        if self.run != run || !self.live() {
            return Ok(false);
        }
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM verification_grants JOIN feature_automation
            USING(run_id) WHERE run_id=? AND command_id=? AND state='Executing')",
        )
        .bind(run.to_string())
        .bind(self.command.to_string())
        .fetch_one(db)
        .await
        .map_err(|_| Error::Storage)
    }

    pub(super) async fn record(
        &self,
        db: &mut SqliteConnection,
        g: &Generation,
    ) -> Result<(), planning::Error> {
        let w = g.workspace.as_ref().ok_or(planning::Error::Stale)?;
        // This is additional authority for an ordinary catalog-bound request.
        // Admission, routing, scopes and capacity remain independent checks.
        if self.run != g.input.run
            || g.protocol != planning::Protocol::V3
            || g.state != planning::State::Launching
            || g.revision != planning::Revision::FIRST
            || w.plan.is_some()
            || !w.settings.permits_feature_automation()
        {
            return Err(planning::Error::Stale);
        }
        sqlx::query(
            "INSERT INTO feature_automation(run_id,command_id,state) VALUES(?,?,'Planning')",
        )
        .bind(self.run.to_string())
        .bind(self.command.to_string())
        .execute(db)
        .await
        .map_err(|_| planning::Error::Storage)?;
        self.owners.lock().unwrap().insert((self.run, self.command));
        Ok(())
    }
}

pub(super) async fn enqueue(
    db: &mut SqliteConnection,
    grant: Option<&Grant>,
    g: &Generation,
    command: RequestId,
) -> Result<(), ScheduleError> {
    let Some(grant) = grant else {
        // A manual enqueue must never be adopted by a planning observer.
        return interrupt(db, g.input.run).await;
    };
    if g.plan().is_some_and(|p| p.repair.is_some()) {
        if grant.command != command
            || crate::verification::policy(db, g)
                .await
                .map_err(|_| ScheduleError::Storage)?
                .is_some()
        {
            return Err(ScheduleError::Unapproved);
        }
        return grant
            .bind_verification(db, g, None)
            .await
            .map_err(|_| ScheduleError::Unapproved);
    }
    if !grant.live()
        || grant.run != g.input.run
        || g.state != planning::State::Review
        || g.revision != planning::Revision::FIRST
        || !g
            .plan()
            .is_some_and(|p| p.disposition == Disposition::Automatic)
    {
        return Err(ScheduleError::Unapproved);
    }
    let written = sqlx::query(
        "UPDATE feature_automation SET state='Executing',enqueue_id=?
        WHERE run_id=? AND command_id=? AND state='Planning'",
    )
    .bind(command.to_string())
    .bind(grant.run.to_string())
    .bind(grant.command.to_string())
    .execute(db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    if written.rows_affected() != 1 {
        return Err(ScheduleError::Stale);
    }
    Ok(())
}

pub(super) async fn interrupt(db: &mut SqliteConnection, run: RunId) -> Result<(), ScheduleError> {
    sqlx::query(
        "UPDATE feature_automation SET state='Stopped'
        WHERE run_id=? AND state IN ('Planning','Executing','Reviewing')",
    )
    .bind(run.to_string())
    .execute(db)
    .await
    .map_err(|_| ScheduleError::Storage)?;
    Ok(())
}

/// End every applicable grant before a control change can be observed.
/// Never let a transient pause or policy tightening resurrect authority.
pub(super) async fn expire(
    db: &mut SqliteConnection,
    project: Option<ProjectId>,
) -> Result<(), ScheduleError> {
    let runs: Vec<String> = sqlx::query_scalar("UPDATE feature_automation SET state='Stopped'
        WHERE state IN ('Planning','Executing','Reviewing') AND (?1 IS NULL OR run_id IN
        (SELECT run_id FROM runs JOIN requests USING(request_id) WHERE project_id=?1)) RETURNING run_id")
        .bind(project.map(|id| id.to_string())).fetch_all(&mut *db).await.map_err(|_| ScheduleError::Storage)?;
    for run in runs {
        scheduler::pause_automated(db, RunId::parse(&run).map_err(|_| ScheduleError::Storage)?)
            .await?;
    }
    Ok(())
}

impl SqliteJournal {
    /// Scope a fresh IPC command to one new planner invocation. No lookup of
    /// an old command forms part of startup, inspection or continuation.
    pub fn with_feature_automation(mut self, run: RunId, command: RequestId) -> Self {
        self.automation = Some(Arc::new(Grant {
            run,
            command,
            owners: self.automation_owners.clone(),
        }));
        self
    }

    pub(super) async fn pause_orphaned_automation(
        &self,
        db: &mut SqliteConnection,
    ) -> Result<(), ScheduleError> {
        let active: Vec<(String, String)> = sqlx::query_as(
            "SELECT run_id,command_id FROM feature_automation WHERE state IN ('Executing','Reviewing')")
            .fetch_all(&mut *db).await.map_err(|_| ScheduleError::Storage)?;
        for (run, command) in active {
            let id = RequestId::parse(&command).map_err(|_| ScheduleError::Storage)?;
            let run = RunId::parse(&run).map_err(|_| ScheduleError::Storage)?;
            if !self.automation_owners.lock().unwrap().contains(&(run, id)) {
                interrupt(db, run).await?;
                scheduler::pause_automated(db, run).await?;
            }
        }
        Ok(())
    }

    pub async fn automation(&self, run: RunId) -> Result<Option<State>, Error> {
        let row: Option<String> =
            sqlx::query_scalar("SELECT json_quote(state) FROM feature_automation WHERE run_id=?")
                .bind(run.to_string())
                .fetch_optional(&self.pool)
                .await
                .map_err(|_| Error::Storage)?;
        row.map(|state| serde_json::from_str(&state).map_err(|_| Error::Storage))
            .transpose()
    }

    /// The profile lock owner calls this before permitting any recovery or
    /// dispatch. Opening a second journal for a UI read cannot stop a run.
    pub async fn expire_automation(&self) -> Result<(), ScheduleError> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|_| ScheduleError::Storage)?;
        expire(&mut tx, None).await?;
        tx.commit().await.map_err(|_| ScheduleError::Storage)
    }

    pub async fn revoke_automation(&self, run: RunId) -> Result<(), Error> {
        if self.stop_automation(run, true).await? {
            Ok(())
        } else {
            Err(Error::Stale)
        }
    }

    /// The driver can observe an uncertain worker before the continuation
    /// wakes up. Fence the remaining queue immediately, retaining any lease.
    pub async fn interrupt_automation(&self, run: RunId) -> Result<(), Error> {
        self.stop_automation(run, false).await.map(drop)
    }

    /// Retire the live grant independently of SQLite. The next reservation
    /// must persist a pause before it can consider a queue whose stop failed.
    pub(super) fn fence_automation(&self, run: RunId) {
        self.automation_owners
            .lock()
            .unwrap()
            .retain(|(owner, _)| *owner != run);
    }

    async fn stop_automation(&self, run: RunId, revoked: bool) -> Result<bool, Error> {
        // Preserve the operator's revocation receipt against a concurrent
        // orphan scan. A failed worker has no reason to wait for the lock.
        if !revoked {
            self.fence_automation(run);
        }
        let tx = self.pool.begin_with("BEGIN IMMEDIATE").await;
        if revoked {
            self.fence_automation(run);
        }
        let mut tx = tx.map_err(|_| Error::Storage)?;
        let stopped = sqlx::query(
            "UPDATE feature_automation SET state=CASE WHEN ? THEN 'Revoked' ELSE 'Stopped' END
            WHERE run_id=? AND state IN ('Planning','Executing','Reviewing')",
        )
        .bind(revoked)
        .bind(run.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        if stopped.rows_affected() == 0 {
            return Ok(false);
        }
        scheduler::pause_automated(&mut tx, run)
            .await
            .map_err(|_| Error::Storage)?;
        if revoked {
            self.record_input(&mut tx, run)
                .await
                .map_err(|_| Error::Storage)?;
        }
        tx.commit().await.map_err(|_| Error::Storage)?;
        Ok(true)
    }

    /// Every review, integration extension and correction rechecks ownership
    /// inside its own write transaction, after candidate and provider reads.
    pub(super) async fn review_authority(
        &self,
        db: &mut SqliteConnection,
        run: RunId,
    ) -> Result<(), Error> {
        self.record_input(db, run)
            .await
            .map_err(|_| Error::Storage)?;
        let Some(grant) = &self.automation else {
            return interrupt(db, run).await.map_err(|_| Error::Storage);
        };
        if grant.run != run || !grant.live() {
            return Err(Error::Stale);
        }
        let written = sqlx::query(
            "UPDATE feature_automation SET state='Reviewing',review_authorized=1
            WHERE run_id=? AND command_id=? AND state IN ('Executing','Reviewing')",
        )
        .bind(run.to_string())
        .bind(grant.command.to_string())
        .execute(db)
        .await
        .map_err(|_| Error::Storage)?;
        if written.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }

    /// A clean, current review is the only success state. No publication
    /// command or delivery permission is derived from this receipt.
    pub async fn finish_automation(&self) -> Result<(), Error> {
        let grant = self.automation.as_ref().ok_or(Error::Stale)?;
        let tx = self.pool.begin_with("BEGIN IMMEDIATE").await;
        // A failed lock acquisition must fence admission as well.
        grant.retire();
        let mut tx = tx.map_err(|_| Error::Storage)?;
        let clear = crate::inspection::automation_complete(&mut tx, grant.run).await?;
        let written = sqlx::query(
            "UPDATE feature_automation SET state=
             CASE WHEN state='Reviewing' AND ? THEN 'Complete' ELSE 'Stopped' END
             WHERE run_id=? AND command_id=? AND state IN ('Planning','Executing','Reviewing')",
        )
        .bind(clear)
        .bind(grant.run.to_string())
        .bind(grant.command.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| Error::Storage)?;
        if written.rows_affected() == 1 && !clear {
            scheduler::pause_automated(&mut tx, grant.run)
                .await
                .map_err(|_| Error::Storage)?;
        }
        tx.commit().await.map_err(|_| Error::Storage)
    }
}
