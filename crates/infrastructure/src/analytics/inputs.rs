use super::*;
use axiom_engine::analytics::{Input, Inputs, Origin};
use sqlx::SqliteConnection;

#[derive(Clone, Copy)]
pub(crate) struct Receipt {
    command: RequestId,
    action: Input,
    origin: Origin,
}

impl SqliteJournal {
    /// Scope attribution to this request's clone. No permission is derived
    /// from the receipt, even when the owner outlives the original window.
    pub fn with_input(mut self, command: RequestId, action: Input, test: bool) -> Self {
        self.input = Some(Receipt {
            command,
            action,
            origin: if test { Origin::Test } else { Origin::Operator },
        });
        self
    }

    pub(crate) async fn record_input(
        &self,
        db: &mut SqliteConnection,
        run: RunId,
    ) -> Result<(), Error> {
        if let Some(receipt) = self.input {
            receipt.persist(db, run).await?;
        }
        Ok(())
    }

    pub(crate) async fn automatic_correction(
        &self,
        db: &mut SqliteConnection,
        run: RunId,
        command: RequestId,
    ) -> Result<(), Error> {
        if self.input.is_some_and(|r| {
            matches!(
                r.action,
                Input::Automate
                    | Input::ReviewAndRepair
                    | Input::PromoteRecovering
                    | Input::RecoverVerification
            )
        }) {
            Receipt {
                command,
                origin: Origin::Engine,
                action: Input::AutomaticCorrection,
            }
            .persist(db, run)
            .await?;
        }
        Ok(())
    }
}

impl Receipt {
    async fn persist(self, db: &mut SqliteConnection, run: RunId) -> Result<(), Error> {
        let origin = serde_json::to_string(&self.origin).map_err(storage)?;
        let action = serde_json::to_string(&self.action).map_err(storage)?;
        // The same scoped clone can append multiple snapshots, checks and
        // re-reviews. Reject a conflicting binding rather than relabelling it.
        let result = sqlx::query(
            "INSERT INTO run_inputs(command_id,run_id,origin,action,review_retry)
            VALUES(?1,?2,json_extract(?3,'$'),json_extract(?4,'$'),
              ?5 AND EXISTS(SELECT 1 FROM current_reviews r JOIN current_schedules s USING(run_id)
                WHERE r.run_id=?2 AND r.schedule_sequence=s.sequence AND json_extract(r.state,'$.stage')='Unsent'))
            ON CONFLICT(command_id) DO UPDATE SET action=excluded.action
            WHERE run_id=excluded.run_id AND action=excluded.action AND origin=excluded.origin",
        )
        .bind(self.command.to_string())
        .bind(run.to_string())
        .bind(origin)
        .bind(action)
        .bind(matches!(self.action, Input::Review | Input::ReviewAndRepair))
        .execute(db)
        .await
        .map_err(storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

pub(super) async fn read(
    db: &mut SqliteConnection,
    project: ProjectId,
) -> Result<std::collections::BTreeMap<String, Inputs>, Error> {
    let rows: Vec<(String, String, String, Option<bool>)> = sqlx::query_as(
        "SELECT i.run_id,json_quote(i.origin),json_quote(i.action),i.review_retry
         FROM requests q JOIN runs r USING(request_id) JOIN run_inputs i USING(run_id)
         WHERE q.project_id=? ORDER BY i.rowid",
    )
    .bind(project.to_string())
    .fetch_all(&mut *db)
    .await
    .map_err(storage)?;
    let mut counts = std::collections::BTreeMap::<String, Inputs>::new();
    for (run, origin, action, review_retry) in rows {
        let action: Input = serde_json::from_str(&action).map_err(storage)?;
        let origin = serde_json::from_str(&origin).map_err(storage)?;
        // A post-upgrade action on an earlier run is not complete coverage.
        if action.begins_run() && review_retry.is_some() {
            counts.entry(run.clone()).or_default();
        }
        if let Some(inputs) = counts.get_mut(&run) {
            inputs.record(origin, action);
            // The same explicit review action both consents and retries.
            if review_retry == Some(true) && origin == Origin::Operator {
                inputs.manual_retry_requests += 1;
                inputs.interventions += 1;
            }
        }
    }
    let approvals: Vec<(String, i64)> = sqlx::query_as(
        "SELECT p.run_id,count(DISTINCT json_extract(p.state,'$.revision'))
         FROM planning p JOIN runs r USING(run_id) JOIN requests q USING(request_id)
         WHERE q.project_id=? AND json_extract(p.state,'$.workspace.plan.disposition')='Automatic'
         GROUP BY p.run_id",
    )
    .bind(project.to_string())
    .fetch_all(db)
    .await
    .map_err(storage)?;
    for (run, count) in approvals {
        if let Some(inputs) = counts.get_mut(&run) {
            inputs.automatic_plan_approvals = count.try_into().map_err(storage)?;
        }
    }
    Ok(counts)
}
