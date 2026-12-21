//! Project policy uses the same write lock as the first planning intent.
//! Selections commit with their own launch reservation, never after dispatch.
use crate::SqliteJournal;
use axiom_engine::{
    clarification::ProjectId,
    ids::RunId,
    routing::{Decision, Error, Policy, Record},
};
use sqlx::SqliteConnection;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

pub(super) async fn read(db: &mut SqliteConnection, project: ProjectId) -> Result<Policy, Error> {
    let saved: Option<String> = sqlx::query_scalar(
        "SELECT policy FROM routing_policies WHERE project_id=? ORDER BY revision DESC LIMIT 1",
    )
    .bind(project.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    let policy: Policy = saved
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(storage)?
        .unwrap_or_default();
    policy.validate().map_err(storage)?;
    Ok(policy)
}

async fn project_policy(db: &mut SqliteConnection, project: ProjectId) -> Result<Policy, Error> {
    let present: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id=? AND archived=0)")
            .bind(project.to_string())
            .fetch_one(&mut *db)
            .await
            .map_err(storage)?;
    if !present {
        return Err(Error::Missing);
    }
    read(db, project).await
}

pub(super) fn decode(point: &str, decision: &str) -> Result<Record, Error> {
    let decision: Decision = serde_json::from_str(decision).map_err(storage)?;
    if decision.chosen.is_none() || decision != decision.replay() {
        return Err(Error::Storage);
    }
    Ok(Record {
        point: serde_json::from_str(point).map_err(storage)?,
        decision,
    })
}

impl SqliteJournal {
    pub async fn routing(&self, project: ProjectId) -> Result<Policy, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let policy = project_policy(&mut tx, project).await?;
        tx.commit().await.map_err(storage)?;
        Ok(policy)
    }

    pub async fn save_routing(
        &self,
        project: ProjectId,
        mut policy: Policy,
    ) -> Result<Policy, Error> {
        policy.validate()?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if project_policy(&mut tx, project).await?.revision != policy.revision {
            return Err(Error::Stale);
        }
        policy.revision = policy.revision.checked_add(1).ok_or(Error::Invalid)?;
        sqlx::query("INSERT INTO routing_policies(project_id,revision,policy) VALUES(?,?,?)")
            .bind(project.to_string())
            .bind(policy.revision)
            .bind(serde_json::to_string(&policy).map_err(storage)?)
            .execute(&mut *tx)
            .await
            .map_err(storage)?;
        crate::automation::expire(&mut tx, Some(project))
            .await
            .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(policy)
    }

    pub async fn routes(&self, run: RunId) -> Result<Vec<Record>, Error> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT point,decision FROM route_decisions WHERE run_id=? ORDER BY id")
                .bind(run.to_string())
                .fetch_all(&self.pool)
                .await
                .map_err(storage)?;
        rows.into_iter().map(|(p, d)| decode(&p, &d)).collect()
    }
}

use axiom_engine::{
    ids::OperationId,
    planning::Generation,
    profiles::Slot,
    routing::{History, Point},
    scheduler::{Launch, Provider},
};

pub(super) async fn history(
    db: &mut SqliteConnection,
    project: ProjectId,
) -> Result<Vec<History>, Error> {
    let rows: Vec<(String, String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT kind,model,count(*),CAST(avg(elapsed_ms) AS INTEGER),
            CAST(avg(passed)*1000 AS INTEGER),max(observed_at)
         FROM route_outcomes WHERE project_id=? GROUP BY kind,model
         HAVING count(*)>=3 ORDER BY kind,model",
    )
    .bind(project.to_string())
    .fetch_all(db)
    .await
    .map_err(storage)?;
    rows.into_iter()
        .map(|(kind, model, n, elapsed, success, observed)| {
            Ok(History {
                slot: if kind == "review" {
                    Slot::Reviewer
                } else {
                    Slot::Worker
                },
                repair: kind == "fix",
                model: serde_json::from_str(&model).map_err(storage)?,
                samples: n.try_into().map_err(storage)?,
                latency_ms: elapsed.try_into().map_err(storage)?,
                success_per_mille: success.try_into().map_err(storage)?,
                observed_at: observed.try_into().map_err(storage)?,
            })
        })
        .collect()
}

/// Only admit a result under its original requested route. An uncertain turn,
/// pre-launch failure, local check or cancellation is never a model sample.
pub(super) async fn outcome(
    db: &mut SqliteConnection,
    project: ProjectId,
    op: OperationId,
    passed: bool,
    review: Option<axiom_engine::clarification::Profile>,
) -> Result<(), Error> {
    let observed = review
        .map(|route| serde_json::to_string(&route))
        .transpose()
        .map_err(storage)?;
    sqlx::query(
        "INSERT INTO route_outcomes(operation,project_id,kind,model,passed,elapsed_ms)
        SELECT operation,?2,CASE WHEN ?4 IS NOT NULL THEN 'review'
            WHEN json_extract(point,'$.Worker.fix') THEN 'fix' ELSE 'worker' END,
            json_quote(json_extract(decision,'$.chosen')),?3,
            max(0,CAST(round((julianday('now')-julianday(recorded_at))*86400000) AS INTEGER))
        FROM route_decisions d WHERE operation=?1
        AND json_quote(json_extract(decision,'$.chosen')) = coalesce(?4,(
            SELECT json_quote(json_extract(state,'$.profile')) FROM worker_steps s
            WHERE s.operation=d.operation AND json_extract(state,'$.binding.status') IN ('Completed','Failed')
            ORDER BY revision DESC LIMIT 1))
        ON CONFLICT(operation) DO NOTHING",
    )
    .bind(op.to_string())
    .bind(project.to_string())
    .bind(passed)
    .bind(observed)
    .execute(db)
    .await
    .map_err(storage)?;
    Ok(())
}

pub(super) fn admitted(
    mut decision: Decision,
    generation: &Generation,
    provider: &Provider,
    slots: u16,
) -> Result<Decision, Error> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs());
    let settings = &generation
        .workspace
        .as_ref()
        .ok_or(Error::Invalid)?
        .settings;
    decision = decision.dated(&settings.routing_history, now);
    decision.request.slots = slots;
    let checked = decision.recheck(decision.alternatives.iter().map(|a| {
        let mut c = a.candidate;
        // An ordinary observation without a bound pool has no reliable
        // capacity for a particular model. The adapter checks it before start.
        if provider.controlled {
            c.available = Some(provider.permitted && provider.paid_usage_allowed_or_unused);
            c.capacity = Some(provider.capacity);
        }
        c
    }));
    if checked.chosen.is_none() || checked.chosen != decision.chosen {
        return Err(Error::Invalid);
    }
    Ok(checked)
}

pub(super) async fn record(
    db: &mut SqliteConnection,
    g: &Generation,
    point: Point,
    decision: &Decision,
) -> Result<(), Error> {
    let operation = match &point {
        Point::Planning(_) => None,
        Point::Worker { operation, .. } | Point::Review(operation) => Some(operation.to_string()),
    };
    sqlx::query("INSERT INTO route_decisions(run_id,point,operation,decision) VALUES(?,?,?,?)")
        .bind(g.input.run.to_string())
        .bind(serde_json::to_string(&point).map_err(storage)?)
        .bind(operation)
        .bind(serde_json::to_string(decision).map_err(storage)?)
        .execute(db)
        .await
        .map_err(storage)?;
    Ok(())
}

/// Restore the decision for inspection only. A grant cannot be reconstructed
/// from this row, including when a start receipt was lost.
pub(super) async fn restore(
    db: &mut SqliteConnection,
    launch: &mut Launch,
    fix: bool,
) -> Result<(), Error> {
    // A corrupted task keeps its lease and conflicts. The scheduler rejects
    // it before dispatch without preventing healthy projects from progressing.
    if !launch.scopes_valid()
        || axiom_engine::execution::writer(&launch.task).is_none()
        || launch
            .generation
            .workspace
            .as_ref()
            .is_none_or(|w| w.settings.routing.is_none())
    {
        return Ok(());
    }
    let operation = launch.lease.operation;
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT point,decision FROM route_decisions WHERE run_id=? AND operation=?")
            .bind(launch.generation.input.run.to_string())
            .bind(operation.to_string())
            .fetch_optional(db)
            .await
            .map_err(storage)?;
    // SQL failures still abort the scan. A missing or malformed decision
    // fences only this observed lease and keeps its capacity reserved.
    let Some(saved) = row.and_then(|(point, body)| decode(&point, &body).ok()) else {
        return Ok(());
    };
    if saved.point
        != (Point::Worker {
            operation,
            task: launch.task.id.clone(),
            fix,
        })
        || saved.decision.request.repair != fix
    {
        return Ok(());
    }
    launch.routing = Some(Box::new(saved.decision));
    if launch.worker_profile().is_err() {
        launch.routing = None;
    }
    Ok(())
}
