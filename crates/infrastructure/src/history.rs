//! Index the workflow snapshot in its original transaction. No recovery path
//! dispatches work, invents an old policy, or associates a reused folder.
use crate::{SqliteJournal, settings};
use axiom_engine::{
    clarification::{self, ProjectId},
    feature,
    history::{Entry, Error, Event, Filter, History, Origin, Workflow},
    ids::RunId,
    planning,
    scheduler::Budget,
};
use serde::{Serialize, de::DeserializeOwned};
use sqlx::SqliteConnection;

pub(super) fn storage<T>(_: T) -> Error {
    Error::Storage
}

pub(super) fn encode<T: Serialize>(value: &T) -> Result<String, Error> {
    serde_json::to_string(value).map_err(storage)
}

pub(super) fn decode<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    serde_json::from_str(text).map_err(storage)
}

async fn owner(
    db: &mut SqliteConnection,
    origin: &Origin,
    legacy: bool,
) -> Result<Option<ProjectId>, Error> {
    if let Origin::Project(project) = origin {
        return Ok(Some(*project));
    }
    if legacy {
        return Ok(None);
    }
    let owners: Vec<String> = match origin {
        Origin::LocalT3(id) => {
            sqlx::query_scalar("SELECT id FROM projects WHERE local_t3=?")
                .bind(id.to_string())
                .fetch_all(db)
                .await
        }
        Origin::Source(path) => {
            sqlx::query_scalar(
                "SELECT p.id FROM projects p, json_each(p.repositories) r
             WHERE json_extract(r.value, '$.registration.target.Local')=?",
            )
            .bind(path.to_str().ok_or(Error::Storage)?)
            .fetch_all(db)
            .await
        }
        Origin::Project(_) => unreachable!(),
    }
    .map_err(storage)?;
    match owners.as_slice() {
        [id] => Ok(Some(ProjectId::parse(id).map_err(storage)?)),
        _ => Ok(None),
    }
}

pub(super) async fn record(
    db: &mut SqliteConnection,
    event: Event,
    legacy_date: Option<&str>,
) -> Result<String, Error> {
    let mut run = event.run.to_string();
    let mut request = event.request.id.to_string();
    let intent = encode(&event.request)?;
    // Pre-v7 operations only guaranteed uniqueness within a workflow.
    // Prefer a previously imported alias on every subsequent append.
    let alias = format!("legacy/{:?}/{run}", event.request.workflow);
    let existing: Option<(String, String)> = sqlx::query_as(
        "SELECT run_id,intent FROM runs JOIN requests USING(request_id)
         WHERE run_id IN (?1,?2) ORDER BY run_id=?2 DESC LIMIT 1",
    )
    .bind(&run)
    .bind(&alias)
    .fetch_optional(&mut *db)
    .await
    .map_err(storage)?;
    let new_run = match existing {
        None => true,
        Some((key, original)) if original == intent => {
            run = key;
            false
        }
        Some((key, original))
            if legacy_date.is_some()
                && key != alias
                && decode::<axiom_engine::history::Request>(&original)?.workflow
                    != event.request.workflow =>
        {
            run = alias;
            true
        }
        Some(_) => return Err(Error::Stale),
    };
    if new_run {
        let project = owner(db, &event.origin, legacy_date.is_some()).await?;
        let project_id = project.map(|p| p.to_string());
        let previous: Option<(Option<String>, String)> =
            sqlx::query_as("SELECT project_id,intent FROM requests WHERE request_id=?")
                .bind(&request)
                .fetch_optional(&mut *db)
                .await
                .map_err(storage)?;
        let conflict = previous.as_ref().is_some_and(|(prior_owner, original)| {
            prior_owner != &project_id || original != &intent
        });
        if conflict {
            if legacy_date.is_none() {
                return Err(Error::Stale);
            }
            // Before v7 the caller could reuse one RequestId for different
            // intents. Disambiguate only the index key. Both the workflow
            // journal and the history projection keep the original ID.
            request = format!("legacy/{request}/{run}");
        }
        if previous.is_none() || conflict {
            sqlx::query("INSERT INTO requests(request_id,project_id,intent) VALUES(?,?,?)")
                .bind(&request)
                .bind(project_id)
                .bind(intent)
                .execute(&mut *db)
                .await
                .map_err(storage)?;
        }
        let settings = if legacy_date.is_some() {
            None
        } else {
            Some(encode(
                &settings::freeze(db, project, event.pin_profiles).await?,
            )?)
        };
        sqlx::query("INSERT INTO runs(run_id,request_id,created,settings) VALUES(?,?,coalesce(?,CURRENT_TIMESTAMP),?)")
            .bind(&run).bind(&request).bind(legacy_date).bind(settings).execute(&mut *db).await.map_err(storage)?;
    }
    sqlx::query("INSERT INTO progress(run_id,revision,status) VALUES(?,?,?)")
        .bind(&run)
        .bind(event.revision)
        .bind(encode(&event.status)?)
        .execute(&mut *db)
        .await
        .map_err(storage)?;
    if let Some(summary) = event.evidence {
        sqlx::query("INSERT INTO evidence(run_id,revision,summary) VALUES(?,?,?)")
            .bind(&run)
            .bind(event.revision)
            .bind(encode(&summary)?)
            .execute(db)
            .await
            .map_err(storage)?;
    }
    Ok(run)
}

/// A failed read changes confidence in a future release, never capacity
/// itself. Ignore late replies to a superseded revision. The original turn
/// stays uncertain across unrelated appends such as a cancellation request.
pub(super) async fn inspection(
    db: &sqlx::SqlitePool,
    workflow: Workflow,
    run: RunId,
    revision: i64,
    confirmed: bool,
) -> Result<(), Error> {
    // A concurrent feature cancellation advances the revision but preserves
    // the binding. Carry only a failed read over that exact transition, and
    // only until there is an observation of the newer revision itself.
    sqlx::query(
        "WITH current AS (
            SELECT r.run_id,
                   (SELECT max(p.revision) FROM progress p WHERE p.run_id=r.run_id) AS latest
            FROM runs r JOIN requests USING(request_id)
            WHERE r.run_id IN (?3,?4) AND json_extract(intent,'$.workflow')=?5
         )
         INSERT INTO turn_observations (run_id,revision,confirmed)
         SELECT c.run_id,?1,?2 FROM current c
         WHERE (c.latest=?1 OR (
             ?5='Implementation' AND ?2=0 AND c.latest=?1+1
             AND NOT EXISTS (SELECT 1 FROM turn_observations o
                             WHERE o.run_id=c.run_id AND o.revision=c.latest)
             AND EXISTS (
                 SELECT 1 FROM features before JOIN features after
                   ON before.revision=?1 AND after.revision=c.latest
                 WHERE json_extract(before.state,'$.id')=?3 AND json_extract(after.state,'$.id')=?3
                   AND json_extract(before.state,'$.cancelled')=0
                   AND json_extract(after.state,'$.cancelled')=1
                   AND json_extract(after.state,'$.phase')='Bound'
                   AND json_extract(after.state,'$.binding.status')='Running'
                   AND json_extract(after.state,'$.binding')=json_extract(before.state,'$.binding')
             )
         ))
         AND ?2<>coalesce((SELECT o.confirmed FROM turn_observations o
                           WHERE o.run_id=c.run_id AND (o.revision=?1 OR (?5='Implementation' AND ?2=0))
                           ORDER BY o.id DESC LIMIT 1),CASE WHEN ?5='Implementation' THEN -1 ELSE 1 END)",
    )
    .bind(revision)
    .bind(confirmed)
    .bind(run.to_string())
    .bind(format!("legacy/{workflow:?}/{run}"))
    .bind(format!("{workflow:?}"))
    .execute(db)
    .await
    .map_err(storage)?;
    Ok(())
}

/// Count the new intent as part of the same serialized SQLite transaction.
/// An unowned run consumes global capacity but never another project's budget.
/// Recovery and terminal observations must always be able to release capacity.
pub(super) async fn within_capacity(
    db: &mut SqliteConnection,
    run: RunId,
    provider: &axiom_engine::scheduler::Provider,
) -> Result<bool, Error> {
    if capacity(db, run)
        .await?
        .check(0, provider.capacity)
        .is_err()
    {
        return Ok(false);
    }
    crate::scheduler::allows_start(db, run, provider)
        .await
        .map_err(storage)
}

pub(super) struct RunLimits {
    owner: Option<String>,
    global: u16,
    project: u16,
    depth: u16,
    pub attempts: u16,
    pub cycles: u16,
    pub ai: axiom_engine::analytics::UsagePolicy,
}

pub(super) async fn run_limits(db: &mut SqliteConnection, run: RunId) -> Result<RunLimits, Error> {
    run_limits_for_key(db, &run.to_string()).await
}

pub(super) async fn run_limits_for_key(
    db: &mut SqliteConnection,
    key: &str,
) -> Result<RunLimits, Error> {
    use axiom_engine::settings::{EffectiveSettings, Limit, Settings};
    let (owner, snapshot, workflow): (Option<String>, Option<String>, String) = sqlx::query_as(
        "SELECT project_id,settings,json_quote(json_extract(intent,'$.workflow'))
         FROM runs JOIN requests USING(request_id) WHERE run_id=?",
    )
    .bind(key)
    .fetch_one(&mut *db)
    .await
    .map_err(storage)?;
    let project = owner
        .as_deref()
        .map(ProjectId::parse)
        .transpose()
        .map_err(storage)?;
    let mut current = settings::read(db, project).await?;
    // Upcoming overrides are for a new run, never an existing one.
    current.next_run = Default::default();
    let live = current.effective().map_err(Error::Invalid)?;
    let frozen: EffectiveSettings = match snapshot {
        Some(text) => decode(&text)?,
        // A pre-v7 clarification can still have an unsent answer. Do not
        // retroactively give it the next run's overrides or store a policy.
        None => live.clone(),
    };
    // Compare the inherited layers at freeze time with those in force now.
    // Consuming NextRun itself advances the preferences revision. Neither
    // that append nor an unrelated edit should revoke a run override.
    let mut inherited = Settings::default();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT scope, overrides FROM preferences p
         WHERE (((scope='user' OR scope='ceilings') AND owner='') OR (scope='project' AND owner=?1))
         AND revision=(SELECT max(revision) FROM preferences
                       WHERE scope=p.scope AND owner=p.owner AND revision<=?2)",
    )
    .bind(&owner)
    .bind(frozen.revision)
    .fetch_all(&mut *db)
    .await
    .map_err(storage)?;
    for (scope, data) in rows {
        match scope.as_str() {
            "user" => inherited.user = decode(&data)?,
            "project" => inherited.project = decode(&data)?,
            "ceilings" => inherited.ceilings = decode(&data)?,
            _ => return Err(Error::Storage),
        }
    }
    let limit = |key| -> Result<u16, Error> {
        let saved = match frozen.limits.get(&key) {
            Some(entry) => entry.value,
            None if Limit::AI.contains(&key) => u16::MAX,
            None => return Err(Error::Storage),
        };
        let mut cap = current.hard_ceiling(key);
        if key == Limit::GlobalAgents
            && let Some(&global) = current.user.limits.get(&key)
        {
            cap = cap.min(global);
        }
        // The global limit is enforced separately. Applying it to both
        // project preferences here can hide a later project tightening.
        let now = current.inherited_limit(key);
        if now < inherited.inherited_limit(key) {
            cap = cap.min(now);
        }
        Ok(saved.min(cap))
    };
    let mut ai = axiom_engine::analytics::UsagePolicy::from_settings(&frozen, &live);
    let mut later = inherited.clone();
    let changes: Vec<(String, String)> = sqlx::query_as(
        "SELECT scope,overrides FROM preferences
         WHERE revision>?2
           AND (((scope='user' OR scope='ceilings') AND owner='') OR (scope='project' AND owner=?1))
         ORDER BY revision",
    )
    .bind(&owner)
    .bind(frozen.revision)
    .fetch_all(&mut *db)
    .await
    .map_err(storage)?;
    for (scope, data) in changes {
        let before = later.clone();
        let value = decode(&data)?;
        match scope.as_str() {
            "user" => later.user = value,
            "project" => later.project = value,
            "ceilings" => later.ceilings = value,
            _ => return Err(Error::Storage),
        }
        ai.tighten(&before, &later);
    }
    // A warning is advisory, so resolving its latest tighter threshold
    // needs no persistent fence. No other AI control can be relaxed this way.
    ai.limits
        .insert(Limit::TokenWarningK, limit(Limit::TokenWarningK)?);
    let workflow: Workflow = decode(&workflow)?;
    let (automation, fixed, product, reviewed) =
        if workflow == Workflow::Planning && !ai.reserve_review {
            sqlx::query_as::<_, (bool, bool, bool, bool)>(
                "SELECT EXISTS(SELECT 1 FROM feature_automation WHERE run_id=?1),
                    EXISTS(SELECT 1 FROM planning p WHERE p.run_id=?1
                        AND json_type(p.state,'$.workspace.plan.repair')='text'),
                    EXISTS(SELECT 1 FROM planning p, json_each(p.state,'$.workspace.plan.impacts') i
                        WHERE p.run_id=?1 AND i.value='NewProduct'),
                    EXISTS(SELECT 1 FROM review_events WHERE run_id=?1)",
            )
            .bind(key)
            .fetch_one(&mut *db)
            .await
            .map_err(storage)?
        } else {
            Default::default()
        };
    ai.apply_workflow(workflow, automation, fixed, product, reviewed);
    Ok(RunLimits {
        owner,
        global: limit(Limit::GlobalAgents)?,
        project: limit(Limit::ProjectAgents)?,
        depth: limit(Limit::Depth)?,
        attempts: limit(Limit::Attempts)?,
        cycles: limit(Limit::RepairCycles)?,
        ai,
    })
}

pub(super) async fn capacity(db: &mut SqliteConnection, run: RunId) -> Result<Budget, Error> {
    let limits = run_limits(db, run).await?;
    capacity_with_limits(db, &limits).await
}

pub(super) async fn capacity_with_limits(
    db: &mut SqliteConnection,
    limits: &RunLimits,
) -> Result<Budget, Error> {
    let owner = &limits.owner;
    // T3 may continue background work while asking a native question or
    // resume it outside this process. Keep that reservation until observed.
    // Local plan questions follow a completed turn and need no active slot.
    let (global,local,running_turns,running_project_turns):(i64,i64,i64,i64)=sqlx::query_as(
        "WITH active AS (
           SELECT requests.project_id, progress.status,
                  coalesce((SELECT o.confirmed FROM turn_observations o
                            WHERE o.run_id=runs.run_id
                              AND (o.revision=progress.revision OR json_extract(intent,'$.workflow')='Implementation')
                            ORDER BY o.id DESC LIMIT 1),1) AS observed,
                  json_extract(g.state,'$.state') AS plan_phase,
                  CASE WHEN json_valid(f.state)
                       THEN json_extract(f.state,'$.id')=substr(runs.run_id,-36)
                        AND json_extract(f.state,'$.phase')='Bound'
                        AND json_extract(f.state,'$.binding.status')='Running'
                  END AS implementing,
                  CASE WHEN json_valid(c.state)
                       THEN json_extract(c.state,'$.id')=substr(runs.run_id,-36)
                        AND json_extract(c.state,'$.phase') IN ('Asking','Finishing')
                  END AS clarifying
           FROM runs JOIN requests USING(request_id) JOIN progress USING(run_id)
           LEFT JOIN planning g ON json_extract(intent,'$.workflow')='Planning'
               AND g.run_id=substr(runs.run_id,-36) AND g.sequence=progress.revision
           LEFT JOIN features f ON json_extract(intent,'$.workflow')='Implementation'
               AND f.revision=progress.revision
           LEFT JOIN clarifications c ON json_extract(intent,'$.workflow')='Clarification'
               AND c.revision=progress.revision
           WHERE progress.revision=(SELECT max(p.revision) FROM progress p WHERE p.run_id=runs.run_id)
         ), occupied AS (
           SELECT project_id, observed AND (plan_phase='Running' OR implementing OR clarifying) AS confirmed
           FROM active WHERE json_extract(status,'$')='Active' OR plan_phase='NativePending'
         )
         SELECT count(*), count(*) FILTER(WHERE project_id=?1),
                count(*) FILTER(WHERE confirmed),
                count(*) FILTER(WHERE confirmed AND project_id=?1)
         FROM occupied",
    )
    .bind(owner)
    .fetch_one(&mut *db)
    .await
    .map_err(storage)?;
    let (scheduled, project_slots, provider): (i64, i64, Option<i64>) = sqlx::query_as(
        "SELECT coalesce(sum(slots), 0), coalesce(sum(slots) FILTER(WHERE project_id=?), 0),
                min(provider_capacity) FROM (SELECT slots,project_id,provider_capacity FROM active_leases
                UNION ALL SELECT slots,project_id,provider_capacity FROM active_reviews)",
    )
    .bind(owner)
    .fetch_one(db)
    .await
    .map_err(storage)?;
    Ok(Budget {
        global: global + scheduled,
        running_turns,
        running_project_turns,
        project: local + project_slots,
        global_limit: limits.global,
        provider_limit: provider
            .map(u16::try_from)
            .transpose()
            .map_err(storage)?
            .unwrap_or(u16::MAX),
        project_limit: limits.project,
        attempts: limits.attempts,
        depth: limits.depth,
    })
}

pub(super) async fn upgrade(db: &mut SqliteConnection) -> Result<(), Error> {
    // Read one bounded workflow snapshot at a time. Leave the source bytes
    // untouched, including old non-JSON rows that cannot identify a run.
    for (query, workflow) in [
        (
            "SELECT rowid,recorded_at,state FROM clarifications WHERE rowid>? AND json_valid(state) ORDER BY rowid LIMIT 1",
            Workflow::Clarification,
        ),
        (
            "SELECT rowid,recorded_at,state FROM features WHERE rowid>? AND json_valid(state) ORDER BY rowid LIMIT 1",
            Workflow::Implementation,
        ),
        (
            "SELECT rowid,recorded_at,state FROM planning WHERE rowid>? AND json_valid(state) ORDER BY rowid LIMIT 1",
            Workflow::Planning,
        ),
    ] {
        let mut last = 0;
        loop {
            let row: Option<(i64, String, String)> = sqlx::query_as(query)
                .bind(last)
                .fetch_optional(&mut *db)
                .await
                .map_err(storage)?;
            let Some((id, date, data)) = row else { break };
            let event = tokio::task::spawn_blocking(move || match workflow {
                Workflow::Clarification => {
                    Event::clarification(&decode::<clarification::Run>(&data)?)
                }
                Workflow::Implementation => Event::feature(&decode::<feature::Run>(&data)?),
                Workflow::Planning => Ok(Event::planning(&decode::<planning::Generation>(&data)?)),
            })
            .await
            .map_err(storage)??;
            record(db, event, Some(&date)).await?;
            last = id;
        }
    }
    Ok(())
}

type Row = (
    String,
    String,
    String,
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
);

impl SqliteJournal {
    pub async fn history(&self, project: ProjectId) -> Result<History, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let filter: Option<String> =
            sqlx::query_scalar("SELECT selection FROM history_filters WHERE project_id=?")
                .bind(project.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT intent, runs.run_id, created, coalesce(s.plan_sequence+s.sequence,progress.revision),
                    coalesce(s.status,progress.status), settings, summary,
                    (SELECT w.state FROM worker_steps w WHERE json_array_length(s.state,'$.tasks')=1
                     AND w.operation=json_extract(s.state,'$.tasks[0].operation')
                     ORDER BY w.revision DESC LIMIT 1),
                    EXISTS(SELECT 1 FROM active_reviews WHERE run_id=runs.run_id)
                    OR EXISTS(SELECT 1 FROM active_publications WHERE run_id=runs.run_id)
             FROM requests JOIN runs USING(request_id) JOIN progress USING(run_id)
             LEFT JOIN evidence USING(run_id,revision)
             LEFT JOIN current_schedules s USING(run_id)
             WHERE requests.project_id=? AND revision=(SELECT max(p.revision) FROM progress p WHERE p.run_id=runs.run_id)
             ORDER BY created DESC, runs.rowid DESC"
        ).bind(project.to_string()).fetch_all(&mut *tx).await.map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        tokio::task::spawn_blocking(move || {
            let entries = rows
                .into_iter()
                .map(
                    |(
                        intent,
                        run,
                        created,
                        revision,
                        status,
                        settings,
                        evidence,
                        worker,
                        pending,
                    )| {
                        let status = decode(&status)?;
                        let evidence = if let Some(worker) = worker {
                            let mut result = Event::feature(&decode(&worker)?)?.evidence;
                            if let Some(ref mut check) = result {
                                check.passed &= status == axiom_engine::history::Status::Finished;
                            }
                            result
                        } else {
                            evidence.as_deref().map(decode).transpose()?
                        };
                        Ok(Entry {
                            request: decode(&intent)?,
                            run: RunId::parse(run.rsplit('/').next().ok_or(Error::Storage)?)
                                .map_err(storage)?,
                            created,
                            revision,
                            // A finished schedule can still be in review or delivery.
                            // Keep the worker's own verification result above intact.
                            status: if pending {
                                axiom_engine::history::Status::Active
                            } else {
                                status
                            },
                            settings: settings.as_deref().map(decode).transpose()?,
                            evidence,
                        })
                    },
                )
                .collect::<Result<_, Error>>()?;
            Ok(History {
                filter: filter
                    .as_deref()
                    .map(decode)
                    .transpose()?
                    .unwrap_or_default(),
                entries,
            })
        })
        .await
        .map_err(storage)?
    }

    pub async fn save_filter(
        &self,
        project: ProjectId,
        expected: Filter,
        filter: Filter,
    ) -> Result<(), Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let saved: Option<String> =
            sqlx::query_scalar("SELECT selection FROM history_filters WHERE project_id=?")
                .bind(project.to_string())
                .fetch_optional(&mut *tx)
                .await
                .map_err(storage)?;
        if saved
            .as_deref()
            .map(decode::<Filter>)
            .transpose()?
            .unwrap_or_default()
            != expected
        {
            return Err(Error::Stale);
        }
        let result = sqlx::query(
            "INSERT INTO history_filters(project_id, selection)
             SELECT id, ? FROM projects WHERE id=?
             ON CONFLICT(project_id) DO UPDATE SET selection=excluded.selection",
        )
        .bind(encode(&filter)?)
        .bind(project.to_string())
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        if result.rows_affected() != 1 {
            return Err(Error::Missing);
        }
        tx.commit().await.map_err(storage)
    }
}
