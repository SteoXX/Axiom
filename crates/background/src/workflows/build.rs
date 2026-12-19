//! Follow an authorized sequence of ordinary scheduled runs. A controller
//! owns no task leases or provider starts. After an interruption only the
//! original schedule, turn, checkout or package can settle a pending step.
use super::{product, review};
use crate::Context;
use axiom_engine::{
    catalog::Change,
    clarification::ProjectId,
    history::Status,
    ids::{RequestId, RunId},
    product::{
        Error, Product, Status as Approval,
        build::{Action, Build, Phase},
    },
    scheduler::{Provider, Schedule, State},
    settings::EffectiveSettings,
};
use axiom_infrastructure::bootstrap;
use std::time::Duration;

async fn settings(ctx: &Context, id: ProjectId) -> Result<EffectiveSettings, Error> {
    ctx.db
        .settings(id)
        .await
        .map_err(|_| Error::Storage)?
        .effective()
        .map_err(|_| Error::Denied)
}

async fn save(ctx: &Context, next: Product) -> Result<Product, Error> {
    ctx.db.save_product(&next).await?;
    ctx.changed();
    Ok(next)
}

async fn schedule(ctx: &Context, id: RunId) -> Result<Schedule, Error> {
    ctx.db
        .schedule(id, &Provider::default())
        .await
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Stale)
}

async fn preflight(ctx: &Context) -> Result<axiom_providers::LocalCli, Error> {
    if ctx.stopping() || ctx.paused().await {
        return Err(Error::Denied);
    }
    let cli = super::provider().await.map_err(|_| Error::Unavailable)?;
    cli.worker().pool().await.map_err(|_| Error::Unavailable)?;
    Ok(cli)
}

pub(super) async fn dispatch(
    ctx: &Context,
    project: ProjectId,
    sequence: i64,
    action: Action,
) -> Result<(), Error> {
    let current = ctx.db.product(project).await?;
    if current.sequence != sequence || current.status != Approval::Approved {
        return Err(Error::Stale);
    }
    if action == Action::Pause {
        return pause(ctx, &current).await;
    }
    let initial = matches!(action, Action::Start { .. });
    let current = if let Action::Start {
        directory,
        automatic,
    } = action.clone()
    {
        bootstrap::verify_empty(&directory, &ctx.profile).await?;
        preflight(ctx).await?;
        let next = current.start_build(Build::new(
            directory,
            automatic,
            settings(ctx, project).await?,
        ))?;
        next.registration()?;
        save(ctx, next).await?
    } else {
        current
    };
    let build = current.execution()?;
    let owner = RunId::parse(&build.operation.to_string()).map_err(|_| Error::Invalid)?;
    let permit = ctx.runs.claim(owner).map_err(|_| Error::Uncertain)?;
    if action == Action::Inspect {
        return inspect(ctx, &current).await;
    }
    if action == Action::AbandonInitialization {
        // The operation lock excludes an in-flight initializer. A complete
        // root must be reconciled, even if its catalog acknowledgement was lost.
        if bootstrap::initialized(&build.directory, build.operation, &current.instructions()?)
            .await
            .is_ok()
        {
            return Err(Error::Denied);
        }
        save(ctx, current.release_initialization()?).await?;
        return Ok(());
    }
    let current = if let Action::Resume { automatic } = action {
        if !build.can_resume() {
            return Err(Error::Denied);
        }
        verify_base(build).await?;
        let fresh = settings(ctx, project).await?;
        let active = match build.active {
            Some(id) => Some(schedule(ctx, id).await?),
            None => None,
        };
        let next = current.transition(|b| {
            b.automatic = automatic;
            *b.settings = fresh;
            b.fault = None;
            b.phase = if active.as_ref().is_some_and(Schedule::finished_while_paused) {
                // A finished schedule is immutable. Explicit consent can
                // advance this exact paused receipt to independent review.
                Phase::Reviewing
            } else if b.active.is_some() {
                Phase::Working
            } else {
                Phase::Ready
            };
        })?;
        ctx.db.resume_product(&next, active.as_ref()).await?;
        ctx.changed();
        next
    } else {
        current
    };
    let owner_ctx = ctx.clone();
    ctx.spawn(async move {
        let _permit = permit;
        let mut current = current;
        let result = follow(&owner_ctx, &mut current, initial).await;
        if let Err(fault) = result
            && let Ok(next) = current.transition(|b| {
                b.fault = Some(fault);
                b.automatic = false;
                if !matches!(
                    b.phase,
                    Phase::Initializing | Phase::Checkpointing | Phase::Packaging
                ) {
                    b.phase = Phase::Blocked;
                }
            })
        {
            // A newer pause or edit wins the comparison.
            let _ = save(&owner_ctx, next).await;
        }
    });
    Ok(())
}

async fn pause(ctx: &Context, current: &Product) -> Result<(), Error> {
    let active = match current.execution()?.active {
        Some(id) => Some(schedule(ctx, id).await?),
        None => None,
    };
    ctx.db.pause_product(current, active.as_ref()).await?;
    ctx.changed();
    Ok(())
}

async fn register(ctx: &Context, p: &Product) -> Result<axiom_engine::ids::RepositoryId, Error> {
    let wanted = p.registration()?;
    let catalog = ctx.db.catalog().await.map_err(|_| Error::Storage)?;
    let project = catalog
        .project(p.project)
        .filter(|p| !p.archived)
        .ok_or(Error::Stale)?;
    let change = if let Some(id) = p.execution()?.repository {
        let repo = project
            .repositories
            .iter()
            .find(|r| {
                r.id == id
                    && r.registration.target == wanted.target
                    && r.registration.base == wanted.base
            })
            .ok_or(Error::Stale)?;
        if repo.registration == wanted {
            return Ok(id);
        }
        Change::Update(p.project, id, wanted.clone())
    } else {
        if let Some(repo) = project
            .repositories
            .iter()
            .find(|r| r.registration == wanted)
        {
            return Ok(repo.id);
        }
        Change::Attach(p.project, wanted.clone())
    };
    let next = ctx
        .db
        .register_product(catalog.revision, change, p)
        .await
        .map_err(|_| Error::Stale)?;
    next.project(p.project)
        .and_then(|p| p.repositories.iter().find(|r| r.registration == wanted))
        .map(|r| r.id)
        .ok_or(Error::Stale)
}

async fn initialize(ctx: &Context, p: &Product, create: bool) -> Result<Product, Error> {
    let b = p.execution()?;
    let instructions = p.instructions()?;
    let head = if create {
        bootstrap::init(&b.directory, &ctx.profile, b.operation, &instructions).await?
    } else {
        bootstrap::initialized(&b.directory, b.operation, &instructions).await?
    };
    let id = register(ctx, p).await?;
    save(
        ctx,
        p.transition(|b| {
            b.base = Some(head);
            b.repository = Some(id);
            b.fault = None;
            b.phase = if create { Phase::Ready } else { Phase::Paused };
        })?,
    )
    .await
}

async fn verify_base(b: &Build) -> Result<(), Error> {
    bootstrap::verify_owner(&b.directory, b.operation).await?;
    bootstrap::verify(&b.directory, b.base.as_ref().ok_or(Error::Stale)?).await
}

async fn inspect(ctx: &Context, p: &Product) -> Result<(), Error> {
    let b = p.execution()?;
    match b.phase {
        Phase::Initializing => {
            initialize(ctx, p, false).await?;
        }
        Phase::Checkpointing => {
            // At the old clean base no delivery took effect. Require a new
            // explicit grant and revalidate the original review before moving it.
            if verify_base(b).await.is_ok() {
                save(
                    ctx,
                    p.transition(|b| {
                        b.pending = None;
                        b.phase = Phase::Paused;
                        b.automatic = false;
                        b.fault = None;
                    })?,
                )
                .await?;
            } else {
                acknowledge(ctx, p, false).await?;
            }
        }
        Phase::Packaging | Phase::Complete => {
            verify_base(b).await?;
            let path = b.package.as_ref().ok_or(Error::Stale)?;
            if b.phase == Phase::Packaging
                && matches!(tokio::fs::symlink_metadata(path).await, Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                // No output exists. Leave the old intent in history. A new
                // explicit grant may allocate a fresh path for the same head.
                save(
                    ctx,
                    p.transition(|b| {
                        b.phase = Phase::Paused;
                        b.automatic = false;
                        b.package = None;
                        b.fault = None;
                    })?,
                )
                .await?;
                return Ok(());
            }
            bootstrap::inspect_package(&b.directory, b.base.as_ref().ok_or(Error::Stale)?, path)
                .await?;
            if b.phase == Phase::Packaging {
                complete(ctx, p).await?;
            }
        }
        _ => {
            verify_base(b).await?;
            if let Some(run) = b.active {
                let s = schedule(ctx, run).await?;
                if s.state == State::Cancelled {
                    ctx.db.release_cancelled_product(p, &s).await?;
                    ctx.changed();
                    return Ok(());
                }
                if let Some(r) = ctx.db.review(run).await.map_err(|_| Error::Storage)?
                    && r.pending()
                {
                    review::run(
                        ctx,
                        review::Request {
                            run,
                            sequence: s.sequence,
                            revision: Some(r.revision),
                            limits: ctx
                                .db
                                .review_limits(run)
                                .await
                                .map_err(|_| Error::Storage)?,
                        },
                        review::Action::Inspect,
                    )
                    .await
                    .map_err(|_| Error::Uncertain)?;
                }
            }
            // Only a controller without a live owner can reach Inspect.
            if b.can_pause() {
                pause(ctx, p).await?;
            }
        }
    }
    Ok(())
}

async fn follow(ctx: &Context, p: &mut Product, initial: bool) -> Result<(), Error> {
    if initial {
        *p = initialize(ctx, p, true).await?;
    } else if p.execution()?.active.is_none() && p.next().is_some() {
        // Changing registered checks is an effect of an accepted resume grant.
        register(ctx, p).await?;
    }
    let mut confirmed = true;
    loop {
        if ctx.stopping() || ctx.paused().await {
            return Err(Error::Denied);
        }
        if ctx.db.product(p.project).await?.sequence != p.sequence {
            return Ok(());
        }
        let b = p.execution()?;
        match b.phase {
            Phase::Ready if p.next().is_none() => return package(ctx, p).await,
            Phase::Ready => {
                verify_base(b).await?;
                let cli = preflight(ctx).await?;
                let run = RunId::parse(&b.operation.to_string()).map_err(|_| Error::Invalid)?;
                product::binding(ctx, p.project, run, &cli).await?;
                *p = ctx.db.enqueue_increment(p, confirmed).await?;
                ctx.wake_workers();
            }
            Phase::Working => {
                let run = b.active.ok_or(Error::Stale)?;
                let s = schedule(ctx, run).await?;
                if s.state == State::Paused {
                    // A Pipeline pause supersedes even a very recent Resume.
                    pause(ctx, p).await?;
                    return Ok(());
                } else if s.status() == Status::Failed || s.state == State::Cancelled {
                    return Err(Error::Denied);
                } else if s.status() == Status::Finished {
                    *p = save(ctx, p.transition(|b| b.phase = Phase::Reviewing)?).await?;
                } else {
                    if !ctx.working() {
                        if !confirmed {
                            return Err(Error::Uncertain);
                        }
                        ctx.wake_workers();
                    }
                    confirmed = false;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
            Phase::Reviewing => {
                review_current(ctx, p).await?;
                *p = ctx.db.reserve_checkpoint(p).await?;
                ctx.changed();
            }
            Phase::Checkpointing => {
                let pending = b.pending.as_ref().ok_or(Error::Stale)?;
                bootstrap::verify_owner(&b.directory, b.operation).await?;
                bootstrap::advance(
                    &b.directory,
                    b.base.as_ref().ok_or(Error::Stale)?,
                    &pending.head,
                )
                .await?;
                *p = acknowledge(ctx, p, true).await?;
                confirmed = false;
            }
            Phase::Paused | Phase::Complete => return Ok(()),
            _ => return Err(Error::Uncertain),
        }
    }
}

async fn review_current(ctx: &Context, p: &Product) -> Result<(), Error> {
    let b = p.execution()?;
    let run = b.active.ok_or(Error::Stale)?;
    verify_base(b).await?;
    let prior = ctx.db.review(run).await.map_err(|_| Error::Storage)?;
    if let Some(r) = prior {
        return if r.clear() {
            Ok(())
        } else if r.pending() {
            Err(Error::Uncertain)
        } else {
            Err(Error::Denied)
        };
    }
    // Review uses this schedule's frozen agents and the current applicable
    // limits. Next-run overrides have already been consumed at enqueue.
    let s = schedule(ctx, run).await?;
    let request = review::Request {
        run,
        sequence: s.sequence,
        revision: None,
        limits: ctx
            .db
            .review_limits(run)
            .await
            .map_err(|_| Error::Storage)?,
    };
    if ctx.db.product(p.project).await?.sequence != p.sequence {
        return Err(Error::Stale);
    }
    review::product(ctx, request, p.sequence)
        .await
        .map_err(|error| match error {
            axiom_engine::feature::Error::ReviewTooLarge => Error::ReviewTooLarge,
            axiom_engine::feature::Error::UnsupportedPatch => Error::UnsupportedPatch,
            axiom_engine::feature::Error::PatchTooLarge => Error::PatchTooLarge,
            _ => Error::Uncertain,
        })
}

async fn acknowledge(ctx: &Context, p: &Product, advance: bool) -> Result<Product, Error> {
    let b = p.execution()?;
    let receipt = b.pending.clone().ok_or(Error::Uncertain)?;
    bootstrap::verify_owner(&b.directory, b.operation).await?;
    bootstrap::verify(&b.directory, &receipt.head).await?;
    let next = p.acknowledge(advance)?;
    save(ctx, next).await
}

async fn package(ctx: &Context, p: &mut Product) -> Result<(), Error> {
    let path = ctx
        .profile
        .join(format!("product-{}.zip", RequestId::new()));
    *p = save(
        ctx,
        p.transition(|b| {
            b.phase = Phase::Packaging;
            b.package = Some(path.clone());
        })?,
    )
    .await?;
    let b = p.execution()?;
    verify_base(b).await?;
    bootstrap::package(&b.directory, b.base.as_ref().ok_or(Error::Stale)?, &path).await?;
    complete(ctx, p).await
}

async fn complete(ctx: &Context, p: &Product) -> Result<(), Error> {
    save(
        ctx,
        p.transition(|b| {
            b.phase = Phase::Complete;
            b.fault = None;
        })?,
    )
    .await?;
    Ok(())
}
