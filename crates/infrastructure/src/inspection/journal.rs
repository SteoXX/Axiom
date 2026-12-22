use super::*;
use axiom_engine::{history::Status, planning::Generation};
use sqlx::SqliteConnection;

pub(crate) async fn latest(db: &mut SqliteConnection, run: RunId) -> Result<Option<Review>, Error> {
    let state: Option<String> =
        sqlx::query_scalar("SELECT state FROM current_reviews WHERE run_id=?")
            .bind(run.to_string())
            .fetch_optional(db)
            .await
            .map_err(storage)?;
    state
        .as_deref()
        .map(history::decode)
        .transpose()
        .map_err(storage)
}

/// Recheck the same product decision in the reservation transaction.
/// A pause can arrive while a completed schedule is in provider preflight.
pub(super) async fn product_grant(
    db: &mut SqliteConnection,
    candidate: &Candidate,
    sequence: Option<i64>,
) -> Result<(), Error> {
    let Some(sequence) = sequence else {
        return Ok(());
    };
    let current: Option<(i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT sequence,json_extract(state,'$.build.active'),json_extract(state,'$.build.phase')
         FROM products WHERE project_id=? ORDER BY sequence DESC LIMIT 1",
    )
    .bind(candidate.input.project.to_string())
    .fetch_optional(db)
    .await
    .map_err(storage)?;
    if current
        != Some((
            sequence,
            Some(candidate.run.to_string()),
            Some("Reviewing".into()),
        ))
    {
        return Err(Error::Stale);
    }
    Ok(())
}

pub(crate) async fn guard(db: &mut SqliteConnection, c: &Candidate) -> Result<Generation, Error> {
    let (schedule, _) = scheduler::load(db, c.run)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)?;
    if schedule.status() != Status::Finished || schedule.sequence != c.sequence {
        return Err(Error::Stale);
    }
    let row: String = sqlx::query_scalar(
        "SELECT state FROM planning WHERE run_id=? ORDER BY sequence DESC LIMIT 1",
    )
    .bind(c.run.to_string())
    .fetch_one(&mut *db)
    .await
    .map_err(storage)?;
    let g: Generation = history::decode(&row).map_err(storage)?;
    if g.sequence != schedule.plan_sequence || g.input != c.input || g.plan() != Some(&c.plan) {
        return Err(Error::Stale);
    }
    crate::planning::guard(db, &g)
        .await
        .map_err(|_| Error::Stale)?;
    Ok(g)
}

impl SqliteJournal {
    pub(super) async fn review_tx(
        &self,
        run: RunId,
        revision: i64,
    ) -> Result<Transaction<'_, Sqlite>, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM active_publications WHERE run_id=?)",
        )
        .bind(run.to_string())
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?
        {
            return Err(Error::Busy);
        }
        if latest(&mut tx, run).await?.map_or(0, |r| r.revision) != revision {
            return Err(Error::Stale);
        }
        Ok(tx)
    }

    pub(super) async fn save_review(&self, review: &mut Review) -> Result<(), Error> {
        let mut tx = self
            .review_tx(review.candidate().run, review.revision)
            .await?;
        append(&mut tx, review).await?;
        tx.commit().await.map_err(storage)
    }
}

pub(super) async fn append(db: &mut SqliteConnection, r: &mut Review) -> Result<(), Error> {
    command(db, r, RequestId::new()).await
}

pub(super) async fn command(
    db: &mut SqliteConnection,
    r: &mut Review,
    request: RequestId,
) -> Result<(), Error> {
    r.revision = r.revision.checked_add(1).ok_or(Error::Storage)?;
    if let Some(route) = r.observed_route
        && matches!(r.stage, Stage::Reviewed | Stage::Exhausted | Stage::Failed)
    {
        crate::routing::outcome(
            db,
            r.candidate().input.project,
            r.job.id,
            r.report.is_some(),
            Some(route),
        )
        .await
        .map_err(storage)?;
    }
    sqlx::query(
        "INSERT INTO review_events(run_id,schedule_sequence,revision,operation,command_id,state)
          VALUES(?,?,?,?,?,?)",
    )
    .bind(r.candidate().run.to_string())
    .bind(r.candidate().sequence)
    .bind(r.revision)
    .bind(r.job.id.to_string())
    .bind(request.to_string())
    .bind(history::encode(r).map_err(storage)?)
    .execute(db)
    .await
    .map_err(storage)?;
    Ok(())
}

pub(super) async fn verified(
    tx: &mut Transaction<'_, Sqlite>,
    r: &mut Review,
) -> Result<(), Error> {
    let mut keys: BTreeSet<_> = r
        .findings
        .iter()
        .filter(|f| f.disposition == Disposition::Resolved)
        .map(|f| f.key.clone())
        .collect();
    // A verified blocker can share its key with an opted-in cosmetic
    // repair. Preserve that streak until the entire authorized unit clears.
    for finding in &r.findings {
        if finding.actionable(r.cosmetics) {
            keys.remove(&finding.key);
        }
    }
    r.stopped.retain(|key| !keys.contains(key));
    r.optional_limits.retain(|key, _| !keys.contains(key));
    let c = r.candidate();
    let budget = quality::budget(tx, c.run).await.map_err(storage)?;
    keys.retain(|key| budget.attempts.contains_key(key));
    if !keys.is_empty() {
        quality::record_verification(tx, c.run, r.job.id, c.sequence, &c.vector, &keys)
            .await
            .map_err(storage)?;
        quality::resolve(tx, c.run, r.job.id, &budget, &keys)
            .await
            .map_err(storage)?;
    }
    Ok(())
}

/// Check session isolation again on recovery, including lost start receipts.
/// T3 may render the same UUID with or without its MCP prefix.
pub(super) async fn independent(db: &mut SqliteConnection, review: &Review) -> Result<bool, Error> {
    let thread = review
        .binding
        .as_ref()
        .ok_or(Error::Stale)?
        .thread
        .to_string();
    sqlx::query_scalar(
        "SELECT NOT EXISTS(
           SELECT 1 FROM planning WHERE run_id=?1 AND substr(json_extract(state,'$.binding.thread'),-36)=?2
           UNION ALL SELECT 1 FROM worker_steps w JOIN schedules s USING(operation)
           WHERE s.run_id=?1 AND substr(json_extract(w.state,'$.binding.thread'),-36)=?2
           UNION ALL SELECT 1 FROM review_events WHERE run_id=?1 AND operation!=?3
           AND substr(json_extract(state,'$.binding.thread'),-36)=?2
        )"
    ).bind(review.candidate().run.to_string()).bind(thread.strip_prefix("mcp:").unwrap_or(&thread))
        .bind(review.job.id.to_string()).fetch_one(db).await.map_err(storage)
}

pub(super) async fn check_limits(
    db: &mut SqliteConnection,
    run: RunId,
    expected: Limits,
) -> Result<(), Error> {
    if Limits::read(db, run).await? != expected {
        return Err(Error::Stale);
    }
    Ok(())
}

/// At a terminal report, report exhaustion immediately. A queued batch has
/// already been charged, so only a strictly lower ceiling revokes that grant.
pub(super) async fn exhausted(
    tx: &mut Transaction<'_, Sqlite>,
    review: &mut Review,
    charged: bool,
) -> Result<(), Error> {
    if !charged && review.stage != Stage::Reviewed {
        return Ok(());
    }
    let run = review.candidate().run;
    let limits = history::run_limits(tx, run).await.map_err(storage)?;
    let spent = quality::budget(tx, run).await.map_err(storage)?;
    let keys: BTreeSet<_> = review
        .findings
        .iter()
        // An existing stop rules out a grant, but a newly confirmed blocker
        // still needs a decision. A queued batch cannot change severity.
        .filter(|f| {
            review.eligible(f)
                || (!charged && f.disposition == Disposition::Confirmed && f.blocking())
        })
        .map(|f| f.key.clone())
        .collect();
    if keys.is_empty() && (charged || review.stopped.is_empty()) {
        return Ok(());
    }
    let over = |used: u16, limit: u16| if charged { used > limit } else { used >= limit };
    let cycles_spent = over(spent.cycles, limits.cycles);
    let previously_stopped = review.stopped.len();
    let mut denied = BTreeSet::new();
    let mut promotions = BTreeMap::<(u16, u16), BTreeSet<ProblemId>>::new();
    for key in keys {
        let used = spent.attempts.get(&key).copied().unwrap_or_default();
        let held = quality::prior_stop(tx, run, None, &BTreeSet::from([key.clone()]))
            .await
            .map_err(storage)?
            .is_some();
        if review.stopped.contains(&key) {
            if !held {
                // Older snapshots only recorded the number already spent.
                let maximum = review.optional_limits.get(&key).copied().unwrap_or(used);
                if maximum == limits.attempts && !cycles_spent && used >= maximum {
                    // Share a receipt with matching new denials in this batch.
                    denied.insert(key);
                } else {
                    promotions.entry((maximum, used)).or_default().insert(key);
                }
            }
            continue;
        }
        if held || cycles_spent || over(used, limits.attempts) {
            review.stopped.insert(key.clone());
            // Preserve a previously answered stop. Keep unequal streaks in
            // separate receipts so partial resolution cannot misstate usage.
            if !held && review.findings.iter().any(|f| f.key == key && f.blocking()) {
                denied.insert(key);
            } else if !held && !cycles_spent {
                review.optional_limits.insert(key, limits.attempts);
            }
        }
    }
    for ((maximum, used), problems) in promotions {
        quality::promote_stop(tx, run, problems, maximum, used)
            .await
            .map_err(storage)?;
    }
    if !denied.is_empty() {
        deny(tx, run, denied).await?
    }
    if !review.stopped.is_empty()
        && ((charged && review.stopped.len() > previously_stopped)
            || (!charged && !review.clear() && !review.disputed() && !review.repairable()))
    {
        review.stage = Stage::Exhausted;
    }
    Ok(())
}

pub(super) async fn deny(
    tx: &mut Transaction<'_, Sqlite>,
    run: RunId,
    keys: BTreeSet<ProblemId>,
) -> Result<(), Error> {
    let limits = history::run_limits(tx, run).await.map_err(storage)?;
    let spent = quality::budget(tx, run).await.map_err(storage)?;
    let mut groups = std::collections::BTreeMap::<u16, BTreeSet<ProblemId>>::new();
    for key in keys {
        let used = spent.attempts.get(&key).copied().unwrap_or_default();
        groups
            .entry(if spent.cycles >= limits.cycles {
                0
            } else {
                used
            })
            .or_default()
            .insert(key);
    }
    for keys in groups.into_values() {
        let (outcome, _) = quality::reserve_repair(tx, run, OperationId::new(), keys)
            .await
            .map_err(storage)?;
        if !matches!(outcome, RepairOutcome::Decision(_)) {
            return Err(Error::Storage);
        }
    }
    Ok(())
}
