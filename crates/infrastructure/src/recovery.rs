//! Receipt recovery reads existing workflow owners. The Inbox persists only
//! typed diagnostics, independent of the journals that authorize effects.
use crate::{Git, SqliteJournal, git, history, inspection::Review};
use axiom_engine::{
    clarification::{self, ProjectId},
    delivery::publication::Publication,
    feature::{self, AgentStatus, Worktrees},
    ids::{OperationId, PlanId, RepositoryId, RunId},
    implementation::Stage,
    planning::{Generation, Revision, TaskId},
    scheduler::{Error, Launch},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Clarification(RunId, OperationId),
    Planning(RunId, PlanId, Revision),
    Implementation(RunId),
    Draft(RunId),
    Worker(RunId, OperationId),
    Review(RunId, OperationId),
    Publication(RunId, RepositoryId, OperationId),
}

impl Target {
    pub fn run(self) -> RunId {
        match self {
            Self::Clarification(run, _)
            | Self::Planning(run, _, _)
            | Self::Implementation(run)
            | Self::Draft(run)
            | Self::Worker(run, _)
            | Self::Review(run, _)
            | Self::Publication(run, _, _) => run,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    ProviderUnavailable,
    Timeout,
    Quota,
    Capacity,
    OriginalSession,
    LinkedTarget,
    CancelRequested,
    CheckoutChanged,
    InterruptedCheck,
    UnconfirmedCommit,
    VerificationReady,
    WorkerReady,
    UnconfirmedPreparation,
    UnconfirmedDelivery,
    DeliveryReady,
}

impl From<clarification::Error> for Cause {
    fn from(error: clarification::Error) -> Self {
        use clarification::Error as E;
        match error {
            E::Unavailable | E::ModelUnavailable => Self::ProviderUnavailable,
            E::Timeout => Self::Timeout,
            E::Quota => Self::Quota,
            E::Limit => Self::Capacity,
            _ => Self::OriginalSession,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub target: Target,
    pub project: Option<ProjectId>,
    pub task: Option<TaskId>,
    pub cause: Cause,
    #[serde(default)]
    pub cancel_requested: bool,
    /// Derived from the current journal in the same read as the notice.
    #[serde(skip)]
    pub terminal: bool,
}

impl Notice {
    pub fn worker(launch: &Launch, cause: Cause) -> Self {
        Self {
            target: Target::Worker(launch.generation.input.run, launch.lease.operation),
            project: Some(launch.task.project),
            task: Some(launch.task.id.clone()),
            cause,
            cancel_requested: launch.lease.cancel_requested,
            terminal: false,
        }
    }
}

pub enum Pending {
    Clarification(clarification::Run),
    Planning(Box<Generation>),
    Implementation(feature::Run),
    Draft(feature::Run),
    Worker(Box<Launch>),
    Review(Box<Review>),
    Publication(Box<Publication>),
}

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl Pending {
    pub fn target(&self) -> Result<Target, Error> {
        Ok(match self {
            Self::Clarification(run) => {
                let operation = match run.phase {
                    clarification::Phase::Launching | clarification::Phase::Asking => run.id,
                    clarification::Phase::Sending | clarification::Phase::Finishing => {
                        run.answer_key.ok_or(Error::Storage)?
                    }
                    _ => return Err(Error::Stale),
                };
                Target::Clarification(
                    run.id.try_into().map_err(storage)?,
                    operation.try_into().map_err(storage)?,
                )
            }
            Self::Planning(plan) => Target::Planning(plan.input.run, plan.id, plan.revision),
            Self::Implementation(run) => {
                Target::Implementation(run.id.try_into().map_err(storage)?)
            }
            Self::Draft(run) => Target::Draft(run.id.try_into().map_err(storage)?),
            Self::Worker(launch) => {
                Target::Worker(launch.generation.input.run, launch.lease.operation)
            }
            Self::Review(review) => Target::Review(review.candidate().run, review.job.id),
            Self::Publication(record) => Target::Publication(
                record.destination.run,
                record.destination.repository,
                record.operation,
            ),
        })
    }

    pub async fn notice(self, db: &SqliteJournal, cause: Cause) -> Result<Notice, Error> {
        let target = self.target()?;
        let project = match &self {
            Self::Planning(plan) => Some(plan.input.project),
            Self::Worker(launch) => return Ok(Notice::worker(launch, cause)),
            Self::Review(review) => Some(review.candidate().input.project),
            _ => db.recovery_owner(target).await?,
        };
        let cancel_requested = matches!(&self, Self::Implementation(run) if run.cancelled);
        Ok(Notice {
            target,
            project,
            task: None,
            cause,
            cancel_requested,
            terminal: false,
        })
    }
}

fn feature_pending(run: &feature::Run) -> bool {
    use feature::Phase as P;
    matches!(
        run.phase,
        P::Preparing | P::Registering | P::Launching | P::Removing
    ) || run
        .binding
        .as_ref()
        .is_some_and(|b| b.status == AgentStatus::Running)
        || run.implementation.as_ref().is_some_and(|task| {
            matches!(
                task.stage,
                Stage::Committing | Stage::Testing | Stage::Committed | Stage::Passed
            ) || (task.stage == Stage::Worker && run.completed())
        })
}

pub async fn verify_candidate_base(run: &feature::Run) -> Result<(), feature::Error> {
    Git.verify(run).await?;
    if git::head(&run.path).await? != run.base {
        return Err(feature::Error::InvalidCandidate);
    }
    Ok(())
}

impl SqliteJournal {
    pub async fn pending_recovery(&self) -> Result<Vec<Pending>, Error> {
        let mut pending = Vec::new();
        if let Some(run) = clarification::Journal::current(self)
            .await
            .map_err(storage)?
            && matches!(
                run.phase,
                clarification::Phase::Launching
                    | clarification::Phase::Asking
                    | clarification::Phase::Sending
                    | clarification::Phase::Finishing
            )
        {
            pending.push(Pending::Clarification(run));
        }
        pending.extend(
            self.latest_generations(None)
                .await
                .map_err(storage)?
                .into_iter()
                .filter(|plan| plan.state.pending())
                .map(|plan| Pending::Planning(Box::new(plan))),
        );
        if let Some(run) = feature::Journal::current(self).await.map_err(storage)? {
            if feature_pending(&run) {
                pending.push(Pending::Implementation(run.clone()));
            }
            if run
                .delivery
                .as_ref()
                .is_some_and(|delivery| delivery.pending())
            {
                pending.push(Pending::Draft(run));
            }
        }
        pending.extend(
            self.active()
                .await?
                .into_iter()
                .map(|launch| Pending::Worker(Box::new(launch))),
        );
        let reviews: Vec<String> =
            sqlx::query_scalar("SELECT state FROM current_reviews ORDER BY run_id")
                .fetch_all(&self.pool)
                .await
                .map_err(storage)?;
        for row in reviews {
            let review: Review = history::decode(&row).map_err(storage)?;
            if review.pending() {
                pending.push(Pending::Review(Box::new(review)));
            }
        }
        let publications: Vec<String> = sqlx::query_scalar(
            "SELECT p.state FROM current_publications p JOIN active_publications a
             USING(run_id,repository) ORDER BY p.run_id,p.repository",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        for row in publications {
            let record = history::decode(&row).map_err(storage)?;
            pending.push(Pending::Publication(Box::new(record)));
        }
        Ok(pending)
    }

    /// Succeeded inputs can become stale while the engine is stopped.
    pub async fn recovery_evidence(&self) -> Result<Vec<(RunId, OperationId)>, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as(concat!(
            "WITH deliveries AS (",
            include_str!("product_deliveries.sql"),
            ")
             SELECT s.run_id, json_extract(task.value,'$.operation')
             FROM current_schedules s, json_each(s.state,'$.tasks') task
             WHERE json_extract(task.value,'$.state')='Succeeded'
               AND NOT EXISTS(SELECT 1 FROM deliveries WHERE run_id=s.run_id)
             ORDER BY s.run_id"
        ))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.into_iter()
            .map(|(run, operation)| {
                Ok((
                    RunId::parse(&run).map_err(storage)?,
                    OperationId::parse(&operation).map_err(storage)?,
                ))
            })
            .collect()
    }

    async fn recovery_owner(&self, target: Target) -> Result<Option<ProjectId>, Error> {
        let run = target.run();
        let row: Option<String> = sqlx::query_scalar(
            "SELECT project_id FROM runs JOIN requests USING(request_id) WHERE run_id=?",
        )
        .bind(run.to_string())
        .fetch_optional(&self.pool)
        .await
        .map_err(storage)?
        .flatten();
        row.map(|id| ProjectId::parse(&id).map_err(storage))
            .transpose()
    }

    pub async fn recovery_inbox(&self, project: Option<ProjectId>) -> Result<Vec<Notice>, Error> {
        let rows: Vec<(String, bool)> = sqlx::query_as(
            "SELECT state, terminal FROM visible_recovery_notices
             WHERE ?1 IS NULL OR project_id=?1 ORDER BY target",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?;
        rows.iter()
            .map(|(row, terminal)| {
                let mut notice: Notice = history::decode(row).map_err(storage)?;
                notice.terminal = *terminal;
                Ok(notice)
            })
            .collect()
    }

    /// The SQL predicate fences a delayed click against the latest receipt.
    /// No grant, evidence, approval or workflow revision is changed.
    pub async fn dismiss_terminal_notice(&self, target: Target) -> Result<(), Error> {
        let deleted = sqlx::query(
            "DELETE FROM recovery_notices WHERE target=?1 AND EXISTS (
                SELECT 1 FROM visible_recovery_notices WHERE target=?1 AND terminal
            )",
        )
        .bind(history::encode(&target).map_err(storage)?)
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        if deleted.rows_affected() != 1 {
            return Err(Error::Stale);
        }
        Ok(())
    }

    pub async fn save_recovery_notice(&self, notice: &Notice) -> Result<(), Error> {
        sqlx::query(
            "INSERT INTO recovery_notices VALUES(?,?,?)
             ON CONFLICT(target) DO UPDATE SET project_id=excluded.project_id,state=excluded.state
             WHERE state<>excluded.state
               AND NOT (json_extract(recovery_notices.state,'$.cancel_requested')=1
                        AND json_extract(excluded.state,'$.cancel_requested')=0)",
        )
        .bind(history::encode(&notice.target).map_err(storage)?)
        .bind(notice.project.map(|id| id.to_string()))
        .bind(history::encode(notice).map_err(storage)?)
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        Ok(())
    }

    pub async fn clear_recovery_notice(&self, target: Target) -> Result<(), Error> {
        // An unchanged Running observation may have started before a
        // concurrent cancellation. Decide against the journal at deletion
        // time, including on startup when cancellation remains available.
        sqlx::query(
            "DELETE FROM recovery_notices WHERE target=?1 AND NOT EXISTS (
                 SELECT 1 FROM (SELECT state FROM features ORDER BY revision DESC LIMIT 1) f
                 WHERE json_extract(f.state,'$.id')=json_extract(?1,'$.Implementation')
                   AND json_extract(f.state,'$.cancelled')=1
                   AND (json_extract(f.state,'$.phase')='Launching'
                        OR json_extract(f.state,'$.binding.status')='Running')
             )",
        )
        .bind(history::encode(&target).map_err(storage)?)
        .execute(&self.pool)
        .await
        .map_err(storage)?;
        Ok(())
    }
}
