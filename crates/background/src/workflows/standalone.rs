//! Own the continuation after a successful launch even when the requesting
//! window has gone away. Observations never carry a fresh start grant.
use super::{Clarification, Clarify, Implementation, NewPlan, Revision, provider};
use crate::{Context, recovery};
use axiom_engine::{
    clarification::{self, Phase},
    delivery,
    feature::{self, AgentStatus, Feature, Journal, Run},
    implementation::{Stage, inspect_local_exact},
    planning::{self, Generation, Planner, State, review},
};
use axiom_infrastructure::{
    Git, Github, SqliteJournal,
    recovery::{Cause, Pending, Target},
    worktree_root,
};
use axiom_providers::LocalCli;
use std::time::Duration;

const INTERVAL: Duration = Duration::from_secs(2);

pub async fn clarify(
    ctx: &Context,
    revision: i64,
    action: Clarify,
) -> Result<Clarification, clarification::Error> {
    let _permit = ctx
        .clarification
        .try_acquire()
        .map_err(|_| clarification::Error::Stale)?;
    let before = clarification::Journal::current(&ctx.db).await?;
    let threads = match provider().await {
        Ok(threads) => threads,
        Err(error) => {
            if matches!(action, Clarify::Inspect)
                && let Some(run) = &before
            {
                if matches!(run.phase, Phase::Asking | Phase::Finishing) {
                    clarification::Journal::record_inspection(&ctx.db, run, false).await?;
                }
                note_clarification(ctx, run, error).await;
            }
            return Err(error);
        }
    };
    let engine = clarification::Clarification {
        journal: ctx.db.clone(),
        threads,
    };
    let started = match action {
        Clarify::Inspect => Ok(before.clone()),
        Clarify::Start(project, brief) => engine.start(revision, project, &brief).await.map(Some),
        Clarify::Answer(question, answer) => {
            engine.answer(revision, &question, &answer).await.map(Some)
        }
    };
    let mut current = match started {
        Ok(Some(run)) => run,
        Ok(None) => return Ok(None),
        Err(error) => {
            // The permit covers both the effect and its diagnosis. A changed
            // operation here belongs to this command.
            if let Some(run) = clarification::Journal::current(&ctx.db).await?
                && before
                    .as_ref()
                    .is_none_or(|old| !same_clarification(old, &run))
            {
                note_clarification(ctx, &run, error).await;
            }
            return Err(error);
        }
    };
    for _ in 0..30 {
        let next = match engine.inspect_exact(&current).await {
            Ok(result) => result,
            Err(error) => {
                note_clarification(ctx, &current, error).await;
                return Err(error);
            }
        };
        if let Ok(target) = Pending::Clarification(current.clone()).target() {
            let _ = ctx.db.clear_recovery_notice(target).await;
        }
        let Some((observed, reply)) = next else {
            return Ok(None);
        };
        if ctx.stopping() || !matches!(observed.phase, Phase::Asking | Phase::Finishing) {
            return Ok(Some((observed, reply)));
        }
        current = observed;
        tokio::time::sleep(INTERVAL).await;
    }
    note_clarification(ctx, &current, clarification::Error::Timeout).await;
    Err(clarification::Error::Timeout)
}

fn same_clarification(first: &clarification::Run, second: &clarification::Run) -> bool {
    first.id == second.id && first.answer_key == second.answer_key
}

async fn note_clarification(ctx: &Context, run: &clarification::Run, error: clarification::Error) {
    if let Some(cause) = recovery::provider_problem(error) {
        recovery::note(ctx, |item| {
            matches!(item, Pending::Clarification(current) if same_clarification(current, run))
        }, cause).await;
    }
}

async fn planner(ctx: &Context) -> Result<Planner<SqliteJournal, LocalCli>, planning::Error> {
    Ok(Planner {
        journal: ctx.db.clone(),
        threads: provider().await?,
    })
}

pub async fn plan(ctx: &Context, input: NewPlan) -> Result<(), planning::Error> {
    let permit = ctx
        .runs
        .claim(input.request.run)
        .map_err(|_| planning::Error::Stale)?;
    let planner = planner(ctx).await?;
    let generation = planner
        .request(&input.project, input.request, input.model, input.settings)
        .await?;
    observe(ctx, planner, generation, permit);
    Ok(())
}

/// Keep the scope on a private journal clone. Ordinary observations,
/// answers and restarts have no way to acquire this permission.
pub(super) async fn automate(
    ctx: &Context,
    command: axiom_engine::ids::RequestId,
    input: NewPlan,
) -> Result<(), planning::Error> {
    if !input.settings.permits_feature_automation() {
        return Err(planning::Error::Stale);
    }
    let run = input.request.run;
    let permit = ctx.runs.claim(run).map_err(|_| planning::Error::Stale)?;
    let mut owner = ctx.clone();
    owner.db = owner.db.with_feature_automation(run, command);
    let planner = planner(&owner).await?;
    let mut current = match planner
        .request(&input.project, input.request, input.model, input.settings)
        .await
    {
        Ok(current) => current,
        Err(error) => {
            owner
                .db
                .finish_automation()
                .await
                .map_err(|_| planning::Error::Storage)?;
            return Err(error);
        }
    };
    ctx.spawn(async move {
        for _ in 0..150 {
            if current.state != State::Running
                || owner.stopping()
                || !matches!(
                    owner.db.automation(run).await,
                    Ok(Some(axiom_infrastructure::automation::State::Planning))
                )
            {
                break;
            }
            tokio::time::sleep(INTERVAL).await;
            match planner.inspect_exact(&current).await {
                Ok(next) => current = next,
                Err(error) => {
                    note_planning(&owner, &current, &error).await;
                    break;
                }
            }
        }
        owner.changed();
        if current.state == State::Review
            && let Err(error) = super::review::follow_feature(&owner, &current, &permit).await
            && let Some(cause) = recovery::feature_problem(error)
        {
            recovery::note(
                &owner,
                |item| matches!(item, Pending::Review(review) if review.candidate().run == run),
                cause,
            )
            .await;
        }
        if owner.db.finish_automation().await.is_err() {
            // Terminal evidence could be unreadable. The scheduler also
            // checks the live owner before another grant. Do not retry any
            // operation to repair a missing local status.
            owner.driver().storage_failure();
            if owner.db.interrupt_automation(run).await.is_err() {
                owner.wake_workers();
            }
        }
        owner.changed();
    });
    Ok(())
}

pub async fn revise(
    ctx: &Context,
    expected: Generation,
    action: Revision,
) -> Result<(), planning::Error> {
    let permit = ctx
        .runs
        .claim(expected.input.run)
        .map_err(|_| planning::Error::Stale)?;
    match action {
        Revision::Edit(change) => {
            review::edit(&ctx.db, &expected, *change).await?;
        }
        Revision::Inspect => {
            if planning::Journal::generation(&ctx.db, expected.input.run)
                .await?
                .as_ref()
                != Some(&expected)
            {
                return Err(planning::Error::Stale);
            }
            let result = match planner(ctx).await {
                Ok(planner) => planner
                    .inspect_exact(&expected)
                    .await
                    .map(|next| (planner, next)),
                Err(error) => {
                    if expected.state == State::Running {
                        planning::Journal::record_inspection(&ctx.db, &expected, false).await?;
                    }
                    Err(error)
                }
            };
            let (planner, next) = match result {
                Ok(observed) => observed,
                Err(error) => {
                    note_planning(ctx, &expected, &error).await;
                    return Err(error);
                }
            };
            let _ = ctx
                .db
                .clear_recovery_notice(Target::Planning(
                    expected.input.run,
                    expected.id,
                    expected.revision,
                ))
                .await;
            observe(ctx, planner, next, permit);
        }
        Revision::Resume => {
            let planner = planner(ctx).await?;
            let next = planner.continue_after_answer(&expected).await?;
            observe(ctx, planner, next, permit);
        }
    }
    Ok(())
}

pub(super) fn observe(
    ctx: &Context,
    planner: Planner<SqliteJournal, LocalCli>,
    mut current: Generation,
    permit: super::Permit,
) {
    let owner = ctx.clone();
    ctx.spawn(async move {
        let _permit = permit;
        while matches!(current.state, State::Running) && !owner.stopping() {
            tokio::time::sleep(INTERVAL).await;
            match planner.inspect_exact(&current).await {
                Ok(next) => current = next,
                Err(error) => {
                    note_planning(&owner, &current, &error).await;
                    break;
                }
            }
        }
        let _ = super::product::finish(&owner, &current).await;
    });
}

async fn note_planning(ctx: &Context, generation: &Generation, error: &planning::Error) {
    if let Some(cause) = recovery::planning_problem(error) {
        recovery::note(
            ctx,
            |item| {
                matches!(item, Pending::Planning(plan)
                if plan.id == generation.id && plan.revision == generation.revision)
            },
            cause,
        )
        .await;
    }
}

type Local = Feature<SqliteJournal, Git, LocalCli>;

async fn local(db: &SqliteJournal) -> Result<Local, feature::Error> {
    Ok(Feature {
        journal: db.clone(),
        git: Git,
        threads: provider().await?,
    })
}

pub async fn implement(
    ctx: &Context,
    revision: i64,
    action: Implementation,
) -> Result<Option<Run>, feature::Error> {
    let db = &ctx.db;
    let claim = || {
        ctx.implementation
            .clone()
            .try_acquire_owned()
            .map_err(|_| feature::Error::Busy)
    };
    let run = match action {
        Implementation::Start(path, request) => {
            let permit = claim()?;
            let previous = db.current().await?;
            let engine = local(db).await?;
            let root = worktree_root(&ctx.profile).await?;
            let run = match engine.implement(revision, &path, &root, request).await {
                Ok(run) => run,
                Err(error) => {
                    if let Some(run) = db.current().await?
                        && previous.as_ref().is_none_or(|old| old.id != run.id)
                    {
                        note_implementation(ctx, &run, error).await;
                    }
                    return Err(error);
                }
            };
            let owner = ctx.clone();
            let original = run.clone();
            ctx.spawn(async move {
                let _permit = permit;
                follow(&owner, engine, original).await;
            });
            run
        }
        Implementation::Inspect => {
            // Both inspect_local and reconcile can append a recovered receipt.
            // Never advance the revision while its original writer is active.
            let Ok(_permit) = claim() else {
                return db.current().await;
            };
            let Some(current) = db.current().await? else {
                return Ok(None);
            };
            let run =
                implementation_result(ctx, &current, inspect_local_exact(db, &Git, &current).await)
                    .await?;
            if matches!(
                run.phase,
                feature::Phase::Preparing | feature::Phase::Launching
            ) || running(&run)
            {
                match provider().await {
                    Ok(threads) => {
                        let engine = Feature {
                            journal: db.clone(),
                            git: Git,
                            threads,
                        };
                        let observed =
                            implementation_result(ctx, &run, engine.reconcile_exact(&run).await)
                                .await?;
                        if observed.cancelled && running(&observed) {
                            note_cancelled_implementation(ctx, &observed).await;
                        } else {
                            let id = observed
                                .id
                                .try_into()
                                .map_err(|_| feature::Error::Storage)?;
                            let _ = db.clear_recovery_notice(Target::Implementation(id)).await;
                        }
                        return Ok(Some(observed));
                    }
                    Err(error) => {
                        if running(&run) {
                            db.record_inspection(&run, false).await?;
                        }
                        note_implementation(ctx, &run, error.into()).await;
                    }
                }
            }
            run
        }
        Implementation::Verify => {
            let _permit = claim()?;
            let run = current_implementation(db, revision).await?;
            implementation_result(ctx, &run, local(db).await?.verify_candidate(revision).await)
                .await?
        }
        Implementation::Cancel => {
            // A live provider turn can still be cancelled. Abandonment of a
            // commit or check requires an absent owner, otherwise its pending
            // receipt would lose the compare-and-swap on this revision.
            let permit = claim().ok();
            if permit.is_none() {
                let current = db
                    .current()
                    .await?
                    .filter(|run| run.revision == revision)
                    .ok_or(feature::Error::Stale)?;
                if current
                    .implementation
                    .is_some_and(|task| task.stage != Stage::Worker)
                {
                    return Err(feature::Error::Busy);
                }
            }
            let run = local(db).await?.cancel(revision).await?;
            if run.phase == feature::Phase::Launching || running(&run) {
                note_cancelled_implementation(ctx, &run).await;
            }
            run
        }
        Implementation::Publish(target, head) => {
            let _permit = claim()?;
            let run = current_implementation(db, revision).await?;
            draft_result(
                ctx,
                &run,
                delivery::publish(db, &Git, &Github, revision, target, &head).await,
            )
            .await?
        }
        Implementation::Reconcile => {
            let _permit = claim()?;
            let run = current_implementation(db, revision).await?;
            draft_result(
                ctx,
                &run,
                delivery::reconcile(db, &Git, &Github, revision).await,
            )
            .await?
        }
    };
    Ok(Some(run))
}

async fn current_implementation(db: &SqliteJournal, revision: i64) -> Result<Run, feature::Error> {
    db.current()
        .await?
        .filter(|run| run.revision == revision)
        .ok_or(feature::Error::Stale)
}

async fn implementation_result(
    ctx: &Context,
    run: &Run,
    result: Result<Run, feature::Error>,
) -> Result<Run, feature::Error> {
    if let Err(error) = &result {
        note_implementation(ctx, run, *error).await;
    }
    result
}

async fn draft_result(
    ctx: &Context,
    run: &Run,
    result: Result<Run, feature::Error>,
) -> Result<Run, feature::Error> {
    if let Err(error) = &result
        && let Some(cause) = recovery::feature_problem(*error)
    {
        recovery::note(
            ctx,
            |item| matches!(item, Pending::Draft(current) if current.id == run.id),
            cause,
        )
        .await;
    }
    result
}

async fn note_cancelled_implementation(ctx: &Context, run: &Run) {
    recovery::note(
        ctx,
        |item| {
            matches!(item, Pending::Implementation(current)
        if current.id == run.id && current.cancelled)
        },
        Cause::CancelRequested,
    )
    .await;
}

fn running(run: &Run) -> bool {
    run.phase == feature::Phase::Bound
        && run
            .binding
            .as_ref()
            .is_some_and(|b| b.status == AgentStatus::Running)
}

// Automatic verification belongs only to the engine that received the
// operator's start. A recovered run requires explicit verification.
async fn follow(ctx: &Context, engine: Local, mut run: Run) {
    let id = run.id;
    while running(&run) && !ctx.stopping() {
        tokio::time::sleep(INTERVAL).await;
        let next = match engine.reconcile_exact(&run).await {
            Ok(next) => next,
            // Cancellation can advance the revision during observation.
            // Follow only the original launch and retain the cancellation.
            Err(feature::Error::Stale) => match engine.journal.current().await {
                Ok(Some(next)) if next.revision > run.revision => next,
                _ => return,
            },
            Err(error) => {
                note_implementation(ctx, &run, error).await;
                return;
            }
        };
        if next.id != id {
            return;
        }
        run = next;
    }
    if run.completed()
        && run
            .implementation
            .as_ref()
            .is_some_and(|i| i.stage == Stage::Worker)
        && !ctx.stopping()
        && !ctx.paused().await
    {
        // The workflow checks the expected revision again before each effect.
        if let Err(error) = engine.verify_candidate(run.revision).await {
            note_implementation(ctx, &run, error).await;
        }
    }
}

async fn note_implementation(ctx: &Context, run: &Run, error: feature::Error) {
    if let Some(cause) = recovery::feature_problem(error) {
        recovery::note(
            ctx,
            |item| {
                matches!(item, Pending::Implementation(current)
            if current.id == run.id)
            },
            cause,
        )
        .await;
    }
}

#[tokio::test]
async fn launch_hands_the_same_plan_to_its_observer_without_an_inspection_gap() {
    use axiom_engine::ids::RunId;
    use tokio::sync::oneshot;
    let owners = super::Owners::default();
    let run = RunId::new();
    let permit = owners.claim(run).unwrap();
    let (release, held) = oneshot::channel();
    let observer = tokio::spawn(async move {
        let _permit = permit;
        held.await.unwrap();
    });
    assert!(matches!(owners.claim(run), Err(feature::Error::Busy)));
    let _other = owners.claim(RunId::new()).unwrap();
    release.send(()).unwrap();
    observer.await.unwrap();
    assert!(owners.claim(run).is_ok());
}
