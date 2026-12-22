//! Review runs outside the worker tree. Its intent holds a profile slot until
//! the original turn reaches an observable terminal state.
pub(crate) mod candidate;
pub(crate) mod failure;
pub(crate) mod journal;
use crate::{SqliteJournal, history, quality, repair, scheduler};
use axiom_engine::{
    clarification::ProjectId,
    feature::{Error, LaunchError},
    ids::{OperationId, RequestId, RunId},
    inspection::{
        Candidate, Disposition, Finding, Job, Packet, Report, ReviewResult, ReviewThreads,
    },
    planning::{Binding, Capability},
    quality::{ProblemId, RepairOutcome},
    settings::Flag,
};
use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, Transaction};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Stage {
    Launching,
    Running,
    Unsent,
    Failed,
    Stale,
    Reviewed,
    Repairing,
    Exhausted,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Review {
    pub revision: i64,
    pub job: Job,
    pub binding: Option<Binding>,
    #[serde(default)]
    pub requested_route: Option<axiom_engine::clarification::Profile>,
    /// The T3 selection verified by inspection, not provider usage or billing.
    #[serde(default)]
    pub observed_route: Option<axiom_engine::clarification::Profile>,
    pub stage: Stage,
    pub report: Option<Report>,
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub stopped: BTreeSet<ProblemId>,
    // Optional stops have no Inbox receipt until they become blocking.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    optional_limits: BTreeMap<ProblemId, u16>,
    pub cycle: u16,
    capacity: u16,
    cosmetics: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Limits {
    pub cycles: u16,
    pub attempts: u16,
    settings_revision: i64,
}

impl Limits {
    pub fn permits_automatic_repair(self, revision: i64) -> bool {
        self.cycles > 0 && self.attempts > 0 && self.settings_revision <= revision
    }

    pub(super) async fn read(db: &mut sqlx::SqliteConnection, run: RunId) -> Result<Self, Error> {
        let limits = history::run_limits(db, run).await.map_err(storage)?;
        // A temporary tightening ends consent even after the value is restored.
        // Another project's preferences and NextRun do not apply to this run.
        let settings_revision = sqlx::query_scalar(
            "SELECT coalesce(max(revision),0) FROM preferences
             WHERE scope IN ('user','ceilings')
             OR (scope='project' AND owner=(SELECT project_id FROM runs JOIN requests USING(request_id) WHERE run_id=?))",
        )
        .bind(run.to_string())
        .fetch_one(db)
        .await
        .map_err(storage)?;
        Ok(Self {
            cycles: limits.cycles,
            attempts: limits.attempts,
            settings_revision,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consent {
    pub request: RequestId,
    pub sequence: i64,
    pub revision: Option<i64>,
    pub limits: Limits,
}

impl Review {
    pub fn dispute_count(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.disposition == Disposition::Disputed)
            .count()
    }

    /// Only a proven pre-dispatch failure permits a second explicit
    /// request for the same candidate. Unknown outcomes keep the first lease.
    pub fn can_start(&self, sequence: i64) -> bool {
        !self.pending()
            && self.stage != Stage::Exhausted
            && (self.candidate().sequence < sequence
                || (self.stage == Stage::Unsent && self.candidate().sequence == sequence))
    }

    pub fn pending(&self) -> bool {
        matches!(self.stage, Stage::Launching | Stage::Running)
    }

    /// Older versions rejected a partial repair when one replacement
    /// line was cited both ways. Only an explicit inspection may recover it.
    pub fn can_inspect(&self) -> bool {
        self.pending()
            || (self.stage == Stage::Failed
                && self.binding.is_some()
                && self.report.is_none()
                && self.job.packet.has_one_prior_blocker())
    }

    pub fn candidate(&self) -> &Candidate {
        &self.job.packet.candidate
    }

    pub fn clear(&self) -> bool {
        matches!(self.stage, Stage::Reviewed | Stage::Exhausted)
            && self
                .report
                .as_ref()
                .is_some_and(|report| self.job.covers(report))
            && !self.findings.iter().any(Finding::blocking)
    }

    pub fn disputed(&self) -> bool {
        self.stage == Stage::Reviewed
            && self
                .findings
                .iter()
                .any(|f| f.disposition == Disposition::Disputed)
    }

    fn eligible(&self, f: &Finding) -> bool {
        !self.stopped.contains(&f.key) && f.actionable(self.cosmetics)
    }

    pub fn repairable(&self) -> bool {
        self.stage == Stage::Reviewed
            && !self.disputed()
            && self.findings.iter().any(|f| self.eligible(f))
    }
}

async fn check_review_budget(db: &mut sqlx::SqliteConnection, job: &Job) -> Result<(), Error> {
    let context = job.context.as_ref().ok_or(Error::InvalidInput)?;
    let a = crate::ai_usage::Admission::current(db, job.packet.candidate.run)
        .await
        .map_err(storage)?;
    if !a.allows(
        axiom_engine::analytics::Role::Review,
        u64::from(context.turns),
    ) || !a.allows_prompt(Some(context.input_bytes as u64))
    {
        return Err(Error::Provider(axiom_engine::clarification::Error::Limit));
    }
    let Some(pin) = &job.agent else {
        return Ok(());
    };
    let spent: i64 =
        sqlx::query_scalar("SELECT count(DISTINCT operation) FROM review_events WHERE run_id=?")
            .bind(job.packet.candidate.run.to_string())
            .fetch_one(db)
            .await
            .map_err(storage)?;
    let needed = context.turns;
    if spent + i64::from(needed) > i64::from(pin.profile.definition.budget) {
        return Err(Error::Provider(axiom_engine::clarification::Error::Limit));
    }
    Ok(())
}

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    pub async fn review_limits(&self, run: RunId) -> Result<Limits, Error> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let limits = Limits::read(&mut tx, run).await?;
        tx.commit().await.map_err(storage)?;
        Ok(limits)
    }

    pub async fn review(&self, run: RunId) -> Result<Option<Review>, Error> {
        journal::latest(&mut *self.pool.acquire().await.map_err(storage)?, run).await
    }

    pub async fn disputed_reviews(&self, project: Option<ProjectId>) -> Result<Vec<Review>, Error> {
        let rows: Vec<String>=sqlx::query_scalar("SELECT r.state FROM current_reviews r JOIN current_schedules s
            USING(run_id) WHERE s.sequence=r.schedule_sequence AND (?1 IS NULL OR s.project_id=?1)
            AND json_extract(r.state,'$.stage')='Reviewed' AND EXISTS(
              SELECT 1 FROM json_each(r.state,'$.findings') f WHERE json_extract(f.value,'$.disposition')='Disputed') ORDER BY r.id")
            .bind(project.map(|id|id.to_string())).fetch_all(&self.pool).await.map_err(storage)?;
        rows.iter()
            .map(|s| history::decode(s).map_err(storage))
            .collect()
    }

    /// Queue only missing checks for the integrated vector. This path has
    /// no reviewer adapter and never grants permission to start a model.
    pub async fn verify_delivery_at(&self, run: RunId, consent: Consent) -> Result<bool, Error> {
        let (candidate, missing) = candidate::build(self, run).await?;
        if candidate.sequence != consent.sequence {
            return Err(Error::Stale);
        }
        let mut tx = self.review_tx(run, consent.revision.unwrap_or(0)).await?;
        journal::guard(&mut tx, &candidate).await?;
        journal::check_limits(&mut tx, run, consent.limits).await?;
        self.review_authority(&mut tx, run).await?;
        if journal::latest(&mut tx, run).await?.is_some_and(|r| {
            r.pending()
                || r.candidate().sequence >= candidate.sequence
                || r.stage == Stage::Exhausted
        }) {
            return Err(Error::Stale);
        }
        if missing.is_empty() {
            candidate.validate()?;
            return Ok(false);
        }
        repair::verify(&mut tx, run, candidate.sequence, consent.request, &missing).await?;
        tx.commit().await.map_err(storage)?;
        Ok(true)
    }

    /// Explicit admission for a completed run. None means final-vector checks
    /// were queued first. The ordinary driver can execute those without AI.
    pub async fn start_review(
        &self,
        run: RunId,
        cli: &impl ReviewThreads,
    ) -> Result<Option<Review>, Error> {
        let limits = self.review_limits(run).await?;
        let revision = self.review(run).await?.map(|r| r.revision);
        let sequence = sqlx::query_scalar("SELECT sequence FROM current_schedules WHERE run_id=?")
            .bind(run.to_string())
            .fetch_one(&self.pool)
            .await
            .map_err(storage)?;
        self.start_review_at(
            run,
            cli,
            Consent {
                request: RequestId::new(),
                limits,
                revision,
                sequence,
            },
        )
        .await
    }

    pub async fn start_review_at(
        &self,
        run: RunId,
        cli: &impl ReviewThreads,
        consent: Consent,
    ) -> Result<Option<Review>, Error> {
        self.start_guarded_review(run, cli, None, consent).await
    }

    pub async fn start_guarded_review(
        &self,
        run: RunId,
        cli: &impl ReviewThreads,
        product_sequence: Option<i64>,
        consent: Consent,
    ) -> Result<Option<Review>, Error> {
        let previous = self.review(run).await?;
        if previous.as_ref().is_some_and(Review::pending) {
            return Err(Error::Busy);
        }
        let (candidate, missing) = candidate::build(self, run).await?;
        if candidate.sequence != consent.sequence
            || previous.as_ref().map(|r| r.revision) != consent.revision
        {
            return Err(Error::Stale);
        }
        if previous.as_ref().is_some_and(|p| {
            !p.can_start(candidate.sequence)
                || (p.stage == Stage::Unsent && p.candidate() != &candidate)
        }) {
            return Err(Error::Stale);
        }
        let revision = previous.as_ref().map_or(0, |p| p.revision);
        let g = journal::guard(
            &mut *self.pool.acquire().await.map_err(storage)?,
            &candidate,
        )
        .await?;
        if !missing.is_empty() {
            let mut tx = self.review_tx(run, revision).await?;
            journal::guard(&mut tx, &candidate).await?;
            journal::product_grant(&mut tx, &candidate, product_sequence).await?;
            journal::check_limits(&mut tx, run, consent.limits).await?;
            self.review_authority(&mut tx, run).await?;
            repair::verify(&mut tx, run, candidate.sequence, consent.request, &missing).await?;
            tx.commit().await.map_err(storage)?;
            return Ok(None);
        }
        let (prior, prior_changes, stopped, optional_limits) = previous
            .map(|p| {
                let (prior, changes) = if p.stage == Stage::Unsent {
                    (p.job.packet.prior, p.job.packet.prior_changes)
                } else {
                    (p.findings, p.job.packet.candidate.changes)
                };
                (prior, changes, p.stopped, p.optional_limits)
            })
            .unwrap_or_default();
        let mut job = Job {
            context: None,
            routing: g
                .routing(axiom_engine::profiles::Slot::Reviewer, false)?
                .map(Box::new),
            agent: g
                .agent(axiom_engine::profiles::Slot::Reviewer)?
                .cloned()
                .map(Box::new),
            id: OperationId::new(),
            project: g.t3_project,
            packet: Packet {
                candidate,
                prior,
                prior_changes,
            },
        };
        // Preserve the typed size rejection before the adapter maps it to
        // invalid input. No review reservation or provider preflight is needed.
        job.prepare()?;
        // Fail locally on an exhausted run. Repeat under the write lock to
        // close the race with a concurrent reservation during discovery.
        check_review_budget(&mut *self.pool.acquire().await.map_err(storage)?, &job).await?;
        let requested_route = cli.review_route(&job);
        let expected = if let Some(decision) = &job.routing {
            Some(decision.profile()?)
        } else {
            job.agent
                .as_ref()
                .filter(|pin| pin.profile.definition.preferred.is_some())
                .and_then(|pin| pin.route().ok())
        };
        if expected.is_some() && expected != requested_route {
            return Err(Error::Provider(axiom_engine::clarification::Error::Denied));
        }
        let provider = cli.preflight(&job).await?;
        if !provider.controlled
            || !provider.permitted
            || !provider.paid_usage_allowed_or_unused
            || !provider.capabilities.contains(&Capability::Read)
        {
            return Err(Error::Provider(axiom_engine::clarification::Error::Denied));
        }
        // Discovery may take seconds. Do not spend a turn if the original
        // writer, detached copy or source changed during that interval.
        if !self.matches_candidate(&job.packet.candidate).await {
            return Err(Error::Stale);
        }
        let mut tx = self.review_tx(run, revision).await?;
        journal::check_limits(&mut tx, run, consent.limits).await?;
        self.review_authority(&mut tx, run).await?;
        journal::product_grant(&mut tx, &job.packet.candidate, product_sequence).await?;
        let current = journal::guard(&mut tx, &job.packet.candidate).await?;
        if current.t3_project != job.project
            || current.agent(axiom_engine::profiles::Slot::Reviewer)? != job.agent.as_deref()
        {
            return Err(Error::Stale);
        }
        check_review_budget(&mut tx, &job).await?;
        if let Some(decision) = job.routing.take() {
            let checked =
                crate::routing::admitted(*decision, &current, &provider, 1).map_err(storage)?;
            crate::routing::record(
                &mut tx,
                &current,
                axiom_engine::routing::Point::Review(job.id),
                &checked,
            )
            .await
            .map_err(storage)?;
            job.routing = Some(Box::new(checked));
        }
        let cosmetics = current
            .workspace
            .as_ref()
            .ok_or(Error::Stale)?
            .settings
            .flags
            .get(&Flag::CosmeticFixes)
            .is_some_and(|v| v.value);
        let mut review = Review {
            revision,
            stage: Stage::Launching,
            binding: None,
            requested_route,
            observed_route: None,
            report: None,
            findings: job.packet.prior.clone(),
            // An optional stop has no Inbox decision to reconstruct it from.
            // Keep it through unrelated work, including unsent launches.
            stopped,
            optional_limits,
            cycle: quality::budget(&mut tx, run).await.map_err(storage)?.cycles,
            job,
            capacity: provider.capacity,
            cosmetics,
        };
        journal::command(&mut tx, &mut review, consent.request).await?;
        if !history::within_capacity(&mut tx, run, &provider)
            .await
            .map_err(storage)?
        {
            return Err(Error::Busy);
        }
        tx.commit().await.map_err(storage)?;
        match cli.launch(&review.job, &provider).await {
            Err(LaunchError::PossiblySent(e)) => return Err(e.into()),
            Err(LaunchError::Unsent(e)) => {
                review.stage = Stage::Unsent;
                self.save_review(&mut review).await?;
                return Err(e.into());
            }
            Ok(binding) => {
                review.binding = Some(binding);
                review.stage = Stage::Running;
                self.save_review(&mut review).await?;
            }
        }
        Ok(Some(review))
    }

    /// Never issues a second start, including when a start receipt was lost.
    pub async fn inspect_review(
        &self,
        run: RunId,
        cli: &impl ReviewThreads,
    ) -> Result<Review, Error> {
        let revision = self.review(run).await?.ok_or(Error::Stale)?.revision;
        self.inspect_review_at(run, cli, RequestId::new(), revision)
            .await
    }

    pub async fn inspect_review_at(
        &self,
        run: RunId,
        cli: &impl ReviewThreads,
        request: RequestId,
        revision: i64,
    ) -> Result<Review, Error> {
        let mut review = self
            .review(run)
            .await?
            .filter(|r| r.can_inspect() && r.revision == revision)
            .ok_or(Error::Stale)?;
        let route = cli.review_route(&review.job);
        if review.requested_route.is_some_and(|r| Some(r) != route)
            || review.observed_route.is_some_and(|r| Some(r) != route)
        {
            return Err(Error::Stale);
        }
        let (binding, result) = cli.inspect(&review.job, review.binding.as_ref()).await?;
        if review
            .binding
            .as_ref()
            .is_some_and(|saved| !saved.same_turn(&binding))
        {
            return Err(Error::Uncertain);
        }
        let recovering = review.stage == Stage::Failed;
        if recovering && !matches!(result, ReviewResult::Completed(_)) {
            return Err(Error::InvalidCandidate);
        }
        let binding = binding.with_previous(review.binding.as_ref());
        if result == ReviewResult::Running
            && review.binding.as_ref() == Some(&binding)
            && review.observed_route == route
        {
            return Ok(review);
        }
        review.observed_route = route;
        review.binding = Some(binding);
        match result {
            ReviewResult::Running => review.stage = Stage::Running,
            ReviewResult::Failed => review.stage = Stage::Failed,
            ReviewResult::Completed(report) => {
                let assessed = review.job.assess(report.clone());
                // Never promote a previously failed review to a clean
                // result or infer a new charge from another observation.
                if recovering
                    && !assessed
                        .as_ref()
                        .is_ok_and(|f| review.job.packet.recovers_blocker(&report, f))
                {
                    return Err(Error::InvalidCandidate);
                }
                let fresh = self.matches_candidate(review.candidate()).await;
                let mut tx = self.review_tx(run, review.revision).await?;
                if !fresh || journal::guard(&mut tx, review.candidate()).await.is_err() {
                    review.stage = Stage::Stale;
                } else if !journal::independent(&mut tx, &review).await? {
                    if recovering {
                        return Err(Error::InvalidCandidate);
                    }
                    review.stage = Stage::Failed;
                } else if let Ok(findings) = assessed {
                    review.report = Some(report);
                    review.findings = findings;
                    review.stage = Stage::Reviewed;
                    journal::verified(&mut tx, &mut review).await?;
                    journal::exhausted(&mut tx, &mut review, false).await?;
                } else {
                    review.stage = Stage::Failed;
                }
                journal::command(&mut tx, &mut review, request).await?;
                tx.commit().await.map_err(storage)?;
                return Ok(review);
            }
        }
        let mut tx = self.review_tx(run, revision).await?;
        journal::command(&mut tx, &mut review, request).await?;
        tx.commit().await.map_err(storage)?;
        Ok(review)
    }

    async fn matches_candidate(&self, candidate: &Candidate) -> bool {
        candidate::matches_recorded(self, candidate).await
    }

    async fn current_report(&self, run: RunId, revision: i64) -> Result<Review, Error> {
        let review = self
            .review(run)
            .await?
            .filter(|r| r.revision == revision && r.stage == Stage::Reviewed)
            .ok_or(Error::Stale)?;
        if !self.matches_candidate(review.candidate()).await {
            return Err(Error::Stale);
        }
        Ok(review)
    }

    pub async fn decide_finding(
        &self,
        request: RequestId,
        run: RunId,
        revision: i64,
        key: &ProblemId,
        confirm: bool,
    ) -> Result<Review, Error> {
        let mut review = self.current_report(run, revision).await?;
        axiom_engine::inspection::decide_finding(&mut review.findings, key, confirm)?;
        let mut tx = self.review_tx(run, revision).await?;
        journal::guard(&mut tx, review.candidate()).await?;
        journal::exhausted(&mut tx, &mut review, false).await?;
        self.record_input(&mut tx, run).await.map_err(storage)?;
        journal::command(&mut tx, &mut review, request).await?;
        tx.commit().await.map_err(storage)?;
        Ok(review)
    }

    /// Charge the entire batch and append the scoped tasks under one lock.
    pub async fn repair_review(&self, run: RunId, revision: i64) -> Result<Review, Error> {
        let limits = self.review_limits(run).await?;
        self.repair_review_at(RequestId::new(), run, revision, limits)
            .await
    }

    pub async fn repair_review_at(
        &self,
        request: RequestId,
        run: RunId,
        revision: i64,
        limits: Limits,
    ) -> Result<Review, Error> {
        let mut review = self.current_report(run, revision).await?;
        if !review.repairable() {
            return Err(Error::InvalidInput);
        }
        // Use the same canonical directory as worker::graph::prepare. No
        // checkout creation or filesystem access under the reservation lock.
        let options = self.pool.connect_options();
        let profile = options.get_filename().parent().ok_or(Error::Storage)?;
        let root = crate::git::canonical(&profile.join("worktrees")).await?;
        let fixes: Vec<_> = review
            .findings
            .iter()
            .filter(|f| review.eligible(f))
            .cloned()
            .collect();
        let mut tx = self.review_tx(run, revision).await?;
        journal::guard(&mut tx, review.candidate()).await?;
        journal::check_limits(&mut tx, run, limits).await?;
        self.review_authority(&mut tx, run).await?;
        let problems = fixes.iter().map(|f| f.key.clone()).collect();
        let (outcome, charged) =
            quality::reserve_repair(&mut tx, run, OperationId::new(), problems)
                .await
                .map_err(storage)?;
        match outcome {
            RepairOutcome::Granted { cycle } => {
                repair::append(
                    &mut tx,
                    request,
                    &fixes,
                    axiom_engine::scheduler::RepairEvidence {
                        candidate: review.candidate(),
                        report: review.report.as_ref().ok_or(Error::Stale)?,
                        charged: &charged,
                    },
                    &root,
                )
                .await?;
                self.automatic_correction(&mut tx, run, request)
                    .await
                    .map_err(storage)?;
                review.cycle = cycle;
                review.stage = Stage::Repairing;
            }
            RepairOutcome::Decision(_) => review.stage = Stage::Exhausted,
            RepairOutcome::AlreadyGranted { .. } => return Err(Error::Stale),
        }
        journal::command(&mut tx, &mut review, request).await?;
        tx.commit().await.map_err(storage)?;
        Ok(review)
    }
}

/// A cap can be tightened while a previously authorized batch waits for
/// capacity. Retire that work atomically so a later relaxation cannot start it.
pub(super) async fn tighten(
    tx: &mut Transaction<'_, Sqlite>,
    project: Option<ProjectId>,
) -> Result<(), Error> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT r.state FROM current_reviews r JOIN current_schedules s
        USING(run_id) WHERE (?1 IS NULL OR s.project_id=?1)
        AND json_extract(r.state,'$.stage') IN ('Reviewed','Repairing','Exhausted')",
    )
    .bind(project.map(|id| id.to_string()))
    .fetch_all(&mut **tx)
    .await
    .map_err(storage)?;
    for row in rows {
        let mut review: Review = history::decode(&row).map_err(storage)?;
        let run = review.candidate().run;
        let charged = matches!(review.stage, Stage::Repairing | Stage::Exhausted);
        let (mut schedule, g) = scheduler::load(tx, run)
            .await
            .map_err(storage)?
            .ok_or(Error::Stale)?;
        if charged && !schedule.has_queued_repair(&g) {
            continue;
        }
        let previous = review.stopped.clone();
        journal::exhausted(tx, &mut review, charged).await?;
        if review.stopped != previous {
            if charged {
                let owners = review
                    .findings
                    .iter()
                    .filter(|f| review.stopped.contains(&f.key) && !previous.contains(&f.key))
                    .map(|f| f.owner.clone())
                    .collect();
                if schedule
                    .retire_repairs(&g, review.candidate(), &owners)
                    .map_err(storage)?
                {
                    review.stage = Stage::Repairing;
                }
                scheduler::extend(tx, &schedule, RequestId::new())
                    .await
                    .map_err(storage)?;
            }
            journal::append(tx, &mut review).await?;
        }
    }
    Ok(())
}

pub(super) async fn automation_complete(
    db: &mut sqlx::SqliteConnection,
    run: RunId,
) -> Result<bool, Error> {
    let Some(review) = journal::latest(db, run).await? else {
        return Ok(false);
    };
    Ok(review.clear() && journal::guard(db, review.candidate()).await.is_ok())
}
