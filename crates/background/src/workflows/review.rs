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
use axiom_providers::LocalCli;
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

pub(super) async fn run(ctx: &Context, request: Request, action: Action) -> Result<(), Error> {
    let cli = super::provider().await?;
    drive(&ctx.db, &cli, ctx, request, action).await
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

// The normal scheduler owns starts and inspections, including other projects.
// Follow only this run. Pausing, a lost result or timing out ends the loop.
async fn finish_batch(
    db: &SqliteJournal,
    ctx: &Context,
    run: RunId,
    prior: i64,
) -> Result<i64, Error> {
    ctx.wake_workers();
    for _ in 0..150 {
        // A newly admitted lease starts with unknown=true until the
        // first worker observation. Do not interrupt a launch in progress.
        admission(ctx).await?;
        let working = ctx.working();
        let current = schedule(db, run).await?;
        if current.derived.is_empty() || current.state != State::Running {
            return Err(Error::Stale);
        }
        if batch_finished(prior, current.sequence, current.status(), working)? {
            return Ok(current.sequence);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err(Error::Uncertain)
}

async fn drive(
    db: &SqliteJournal,
    cli: &LocalCli,
    ctx: &Context,
    request: Request,
    action: Action,
) -> Result<(), Error> {
    let Request {
        run,
        mut sequence,
        mut revision,
        limits,
    } = request;
    if db.review(run).await?.map(|r| r.revision) != revision {
        return Err(Error::Stale);
    }
    if action == Action::Inspect {
        db.inspect_review_at(run, cli, RequestId::new(), revision.ok_or(Error::Stale)?)
            .await?;
        return Ok(());
    }
    if schedule(db, run).await?.sequence != sequence || db.review_limits(run).await? != limits {
        return Err(Error::Stale);
    }
    admission(ctx).await?;
    if action == Action::Checks {
        if db
            .verify_delivery_at(
                run,
                Consent {
                    request: RequestId::new(),
                    sequence,
                    revision,
                    limits,
                },
            )
            .await?
        {
            finish_batch(db, ctx, run, sequence).await?;
        }
        return Ok(());
    }
    if action == Action::Repair {
        let batch = db
            .repair_review_at(RequestId::new(), run, revision.ok_or(Error::Stale)?, limits)
            .await?;
        if batch.stage != Stage::Repairing {
            return Ok(());
        }
        revision = Some(batch.revision);
        sequence = finish_batch(db, ctx, run, sequence).await?;
    }
    // One initial review and at most one re-review per granted cycle.
    // The journal also checks live limits and attempts for every problem.
    for _ in 0..=limits.cycles {
        let mut checks_queued = false;
        let mut review = loop {
            admission(ctx).await?;
            let current = schedule(db, run).await?;
            if current.sequence != sequence
                || current.status() != Status::Finished
                || db.review(run).await?.map(|r| r.revision) != revision
            {
                return Err(Error::Stale);
            }
            if let Some(review) = db
                .start_review_at(
                    run,
                    cli,
                    Consent {
                        request: RequestId::new(),
                        sequence,
                        revision,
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
            sequence = finish_batch(db, ctx, run, sequence).await?;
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
                .inspect_review_at(run, cli, RequestId::new(), review.revision)
                .await?;
            if review.job.id != operation || review.candidate().sequence != sequence {
                return Err(Error::Stale);
            }
        }
        if action != Action::Automatic || !review.repairable() {
            return Ok(());
        }
        admission(ctx).await?;
        if db.review_limits(run).await? != limits {
            return Err(Error::Stale);
        }
        let batch = db
            .repair_review_at(RequestId::new(), run, review.revision, limits)
            .await?;
        if batch.stage != Stage::Repairing {
            return Ok(());
        }
        revision = Some(batch.revision);
        sequence = finish_batch(db, ctx, run, sequence).await?;
    }
    Ok(())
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
