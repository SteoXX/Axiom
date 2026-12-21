//! One explicit action owns review, bounded repairs and verification.
//! No saved review grants a fresh launch on process restart.
use crate::Context;
use axiom_engine::{
    feature::Error,
    history::Status,
    ids::{RequestId, RunId},
    scheduler::{Provider, Schedule, State},
};
use axiom_infrastructure::{
    SqliteJournal,
    inspection::{Consent, Limits, Stage},
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub enum Action {
    Checks,
    Only,
    Automatic,
    Inspect,
    Repair,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct Request {
    pub run: RunId,
    pub sequence: i64,
    pub revision: Option<i64>,
    pub limits: Limits,
}

async fn admission(ctx: &Context) -> Result<(), Error> {
    if ctx.stopping() || ctx.paused().await {
        return Err(Error::Busy);
    }
    Ok(())
}

async fn schedule(db: &SqliteJournal, run: RunId) -> Result<Schedule, Error> {
    db.schedule(run, &Provider::default())
        .await
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Stale)
}

fn batch_finished(prior: i64, sequence: i64, status: Status, working: bool) -> Result<bool, Error> {
    if sequence <= prior {
        return Err(Error::Stale);
    }
    if status == Status::Finished {
        return Ok(true);
    }
    if !working || status == Status::Failed {
        return Err(Error::Uncertain);
    }
    Ok(false)
}

enum Batch {
    Initial,
    Derived,
}

// The normal scheduler owns starts and inspections, including other projects.
// Follow only this run. Pausing, a lost result or timing out ends the loop.
async fn finish_batch(
    db: &SqliteJournal,
    ctx: &Context,
    run: RunId,
    prior: i64,
    batch: Batch,
) -> Result<i64, Error> {
    ctx.wake_workers();
    for _ in 0..150 {
        // A newly admitted lease starts with unknown=true until the
        // first worker observation. Do not interrupt a launch in progress.
        admission(ctx).await?;
        let working = ctx.working();
        let current = schedule(db, run).await?;
        if (matches!(batch, Batch::Derived) && current.derived.is_empty())
            || current.state != State::Running
        {
            return Err(Error::Stale);
        }
        if batch_finished(prior, current.sequence, current.status(), working)? {
            return Ok(current.sequence);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(Error::Uncertain)
}

impl Request {
    async fn repair(&mut self, ctx: &Context) -> Result<bool, Error> {
        admission(ctx).await?;
        if ctx.db.review_limits(self.run).await? != self.limits {
            return Err(Error::Stale);
        }
        let batch = ctx
            .db
            .repair_review_at(
                RequestId::new(),
                self.run,
                self.revision.ok_or(Error::Stale)?,
                self.limits,
            )
            .await?;
        if batch.stage != Stage::Repairing {
            return Ok(false);
        }
        self.revision = Some(batch.revision);
        self.sequence = finish_batch(&ctx.db, ctx, self.run, self.sequence, Batch::Derived).await?;
        Ok(true)
    }
}

pub(super) async fn run(ctx: &Context, request: Request, action: Action) -> Result<(), Error> {
    let _permit = ctx.runs.claim(request.run)?;
    dispatch(ctx, request, action, None).await
}

pub(super) async fn product(ctx: &Context, request: Request, sequence: i64) -> Result<(), Error> {
    let _permit = ctx.runs.claim(request.run)?;
    dispatch(ctx, request, Action::Only, Some(sequence)).await
}

async fn dispatch(
    ctx: &Context,
    mut request: Request,
    action: Action,
    product_sequence: Option<i64>,
) -> Result<(), Error> {
    let Request { run, limits, .. } = request;
    let db = &ctx.db;
    if db.review(run).await?.map(|r| r.revision) != request.revision {
        return Err(Error::Stale);
    }
    if action == Action::Inspect {
        let cli = super::provider().await?;
        db.inspect_review_at(
            run,
            &cli,
            RequestId::new(),
            request.revision.ok_or(Error::Stale)?,
        )
        .await?;
        return Ok(());
    }
    if schedule(db, run).await?.sequence != request.sequence
        || db.review_limits(run).await? != limits
    {
        return Err(Error::Stale);
    }
    admission(ctx).await?;
    if action == Action::Checks {
        if db
            .verify_delivery_at(
                run,
                Consent {
                    request: RequestId::new(),
                    sequence: request.sequence,
                    revision: request.revision,
                    limits,
                },
            )
            .await?
        {
            finish_batch(db, ctx, run, request.sequence, Batch::Derived).await?;
        }
        return Ok(());
    }
    let cli = super::provider().await?;
    if action == Action::Repair && !request.repair(ctx).await? {
        return Ok(());
    }
    // One initial review and at most one re-review per granted cycle.
    // The journal also checks live limits and attempts for every problem.
    for _ in 0..=limits.cycles {
        let mut checks_queued = false;
        let mut review = loop {
            admission(ctx).await?;
            let current = schedule(db, run).await?;
            if current.sequence != request.sequence
                || current.status() != Status::Finished
                || db.review(run).await?.map(|r| r.revision) != request.revision
            {
                return Err(Error::Stale);
            }
            if let Some(review) = db
                .start_guarded_review(
                    run,
                    &cli,
                    product_sequence,
                    Consent {
                        request: RequestId::new(),
                        sequence: request.sequence,
                        revision: request.revision,
                        limits,
                    },
                )
                .await?
            {
                break review;
            }
            if checks_queued {
                return Err(Error::InvalidCandidate);
            }
            checks_queued = true;
            request.sequence = finish_batch(db, ctx, run, request.sequence, Batch::Derived).await?;
        };
        let operation = review.job.id;
        for _ in 0..90 {
            if ctx.stopping() {
                return Err(Error::Uncertain);
            }
            if !review.pending() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
            review = db
                .inspect_review_at(run, &cli, RequestId::new(), review.revision)
                .await?;
            if review.job.id != operation || review.candidate().sequence != request.sequence {
                return Err(Error::Stale);
            }
        }
        if action != Action::Automatic || !review.repairable() {
            return Ok(());
        }
        request.revision = Some(review.revision);
        if !request.repair(ctx).await? {
            return Ok(());
        }
    }
    Ok(())
}

/// Called under the original planning permit. A second window cannot
/// take over the review between enqueue and the first completed batch.
pub(super) async fn follow_feature(
    ctx: &Context,
    plan: &axiom_engine::planning::Generation,
    _permit: &super::Permit,
) -> Result<(), Error> {
    use axiom_engine::planning::review::Disposition;
    let run = plan.input.run;
    if !plan
        .plan()
        .is_some_and(|p| p.disposition == Disposition::Automatic)
        || !ctx.db.automation(run).await?.is_some_and(|s| s.active())
    {
        return Err(Error::Stale);
    }
    admission(ctx).await?;
    let limits = ctx.db.review_limits(run).await?;
    crate::scheduler::worker()
        .await
        .map_err(|_| Error::Busy)?
        .pool()
        .await
        .map_err(|_| Error::Busy)?;
    ctx.db
        .enqueue_local(RequestId::new(), plan, Default::default(), false)
        .await
        .map_err(|_| Error::Stale)?;
    let sequence = finish_batch(&ctx.db, ctx, run, 0, Batch::Initial).await?;
    dispatch(
        ctx,
        Request {
            run,
            sequence,
            revision: None,
            limits,
        },
        Action::Automatic,
        None,
    )
    .await
}

#[test]
fn re_review_requires_a_new_completed_schedule() {
    assert_eq!(
        batch_finished(5, 5, Status::Finished, false),
        Err(Error::Stale)
    );
    assert_eq!(
        batch_finished(5, 6, Status::Failed, true),
        Err(Error::Uncertain)
    );
    for status in [Status::Active, Status::Waiting] {
        assert_eq!(batch_finished(5, 6, status, true), Ok(false));
        assert_eq!(batch_finished(5, 6, status, false), Err(Error::Uncertain));
    }
    assert_eq!(batch_finished(5, 7, Status::Finished, false), Ok(true));
}

#[test]
fn active_review_excludes_only_its_own_run_until_the_owner_exits() {
    let owners = super::Owners::default();
    let run = RunId::new();
    let owner = owners.claim(run).unwrap();
    assert!(matches!(owners.claim(run), Err(Error::Busy)));
    let _other = owners.claim(RunId::new()).unwrap();
    drop(owner);
    let _inspector = owners.claim(run).unwrap();
}

/// This grant covers the initial writer, integrated checks and one independent
/// review only. Further fixes and delivery retain their existing consent gates.
pub(super) async fn follow_repair(
    ctx: &Context,
    run_id: RunId,
    limits: Limits,
) -> Result<(), Error> {
    let sequence = finish_batch(&ctx.db, ctx, run_id, 0, Batch::Initial).await?;
    if ctx.db.review_limits(run_id).await? != limits {
        return Err(Error::Stale);
    }
    run(
        ctx,
        Request {
            run: run_id,
            sequence,
            revision: None,
            limits,
        },
        Action::Only,
    )
    .await
}
