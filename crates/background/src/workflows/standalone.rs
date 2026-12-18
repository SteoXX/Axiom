//! Own the continuation after a successful launch even when the requesting
//! window has gone away. Observations never carry a fresh start grant.
use super::{Clarification, Clarify, Implementation, NewPlan, Revision, provider};
use crate::{Context, recovery};
use axiom_engine::{
    clarification::{self, Phase},
    delivery,
    feature::{self, AgentStatus, Feature, Journal, Run},
    implementation::{Stage, inspect_local},
    planning::{self, Generation, Planner, State, review},
};
use axiom_infrastructure::{Git, Github, SqliteJournal, recovery::Pending, worktree_root};
use axiom_providers::LocalCli;
use std::time::Duration;

const INTERVAL: Duration = Duration::from_secs(2);

pub async fn clarify(
    ctx: &Context,
    revision: i64,
    action: Clarify,
) -> Result<Clarification, clarification::Error> {
    let engine = clarification::Clarification {
        journal: ctx.db.clone(),
        threads: provider().await?,
    };
    match action {
        Clarify::Inspect => {}
        Clarify::Start(project, brief) => {
            engine.start(revision, project, &brief).await?;
        }
        Clarify::Answer(question, answer) => {
            engine.answer(revision, &question, &answer).await?;
        }
    }
    for _ in 0..30 {
        let result = engine.inspect().await?;
        if ctx.stopping()
            || result
                .as_ref()
                .is_none_or(|(run, _)| !matches!(run.phase, Phase::Asking | Phase::Finishing))
        {
            return Ok(result);
        }
        tokio::time::sleep(INTERVAL).await;
    }
    Err(clarification::Error::Timeout)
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
            let planner = planner(ctx).await?;
            let next = planner.inspect_exact(&expected).await?;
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

fn observe(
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
                    if let Some(cause) = recovery::planning_problem(&error) {
                        recovery::note(
                            &owner,
                            |item| {
                                matches!(item, Pending::Planning(plan)
                            if plan.id == current.id && plan.revision == current.revision)
                            },
                            cause,
                        )
                        .await;
                    }
                    break;
                }
            }
        }
    });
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
            let engine = local(db).await?;
            let root = worktree_root(&ctx.profile).await?;
            let run = engine.implement(revision, &path, &root, request).await?;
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
            let Some(run) = inspect_local(db, &Git).await? else {
                return Ok(None);
            };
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
                        return engine.reconcile_exact(&run).await.map(Some);
                    }
                    Err(error) => note_implementation(ctx, &run, error.into()).await,
                }
            }
            run
        }
        Implementation::Verify => {
            let _permit = claim()?;
            local(db).await?.verify_candidate(revision).await?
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
            local(db).await?.cancel(revision).await?
        }
        Implementation::Publish(target, head) => {
            let _permit = claim()?;
            delivery::publish(db, &Git, &Github, revision, target, &head).await?
        }
        Implementation::Reconcile => {
            let _permit = claim()?;
            delivery::reconcile(db, &Git, &Github, revision).await?
        }
    };
    Ok(Some(run))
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
        let next = match engine.reconcile().await {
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
