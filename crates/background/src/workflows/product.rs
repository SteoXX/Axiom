//! A product is a local decision record. Only Generate can reserve a new
//! planner turn. Inspection can import an existing reply even with T3 offline.
use crate::Context;
use axiom_engine::{
    catalog::Change,
    clarification::ProjectId,
    ids::RunId,
    planning::{Generation, Journal, Model, Planner, Protocol, State},
    product::{Action, Error, Product},
};
use axiom_providers::LocalCli;

pub(super) async fn dispatch(
    ctx: &Context,
    project: ProjectId,
    sequence: i64,
    action: Action,
) -> Result<(), Error> {
    let current = ctx.db.product(project).await?;
    if current.sequence != sequence {
        return Err(Error::Stale);
    }
    match action {
        Action::Generate(model) => {
            let cli = super::provider().await.map_err(|_| Error::Unavailable)?;
            let run = RunId::new();
            let permit = ctx.runs.claim(run).map_err(|_| Error::Stale)?;
            let pending = current.begin(run)?;
            ctx.db.save_product(&pending).await?;
            ctx.changed();
            match launch(ctx, &pending, run, model, cli).await {
                Ok((planner, generation)) => {
                    super::standalone::observe(ctx, planner, generation, permit);
                    Ok(())
                }
                Err(error) => {
                    // Without a durable Generation the planner cannot have
                    // launched. An uncertain start retains its original run.
                    settle(ctx, &pending, run).await?;
                    Err(error)
                }
            }
        }
        Action::Inspect => {
            let run = current.planning.ok_or(Error::Stale)?;
            let permit = ctx.runs.claim(run).map_err(|_| Error::Uncertain)?;
            if let Some(generation) = settle(ctx, &current, run).await? {
                let cli = super::provider().await.map_err(|_| Error::Unavailable)?;
                let planner = Planner {
                    journal: ctx.db.clone(),
                    threads: cli,
                };
                let next = planner
                    .inspect_exact(&generation)
                    .await
                    .map_err(|_| Error::Uncertain)?;
                if next.state.pending() {
                    super::standalone::observe(ctx, planner, next, permit);
                } else {
                    finish(ctx, &next).await?;
                }
            }
            Ok(())
        }
        edit => {
            // Decoding an optional image must not occupy the engine executor.
            let next = tokio::task::spawn_blocking(move || current.apply(edit))
                .await
                .map_err(|_| Error::Invalid)??;
            ctx.db.save_product(&next).await
        }
    }
}

type Local = Planner<axiom_infrastructure::SqliteJournal, LocalCli>;

async fn launch(
    ctx: &Context,
    draft: &Product,
    run: RunId,
    model: Model,
    cli: LocalCli,
) -> Result<(Local, Generation), Error> {
    let db = &ctx.db;
    let t3 = binding(ctx, draft.project, run, &cli).await?;
    let settings = db
        .settings(draft.project)
        .await
        .map_err(|_| Error::Storage)?
        .effective()
        .map_err(|_| Error::Denied)?;
    let planner = Planner {
        journal: db.clone(),
        threads: cli,
    };
    let result = planner.product(draft, t3, model, settings).await;
    super::note_plan(
        ctx,
        run,
        axiom_engine::planning::Revision::FIRST,
        &result.as_ref().map(|_| ()).map_err(Clone::clone),
    )
    .await;
    let generation = result.map_err(|e| match e {
        axiom_engine::planning::Error::Limit => Error::Denied,
        axiom_engine::planning::Error::Provider(
            axiom_engine::clarification::Error::InvalidInput,
        ) => Error::Invalid,
        _ => Error::Uncertain,
    })?;
    Ok((planner, generation))
}

async fn settle(ctx: &Context, current: &Product, run: RunId) -> Result<Option<Generation>, Error> {
    let Some(g) = ctx.db.generation(run).await.map_err(|_| Error::Storage)? else {
        ctx.db.save_product(&current.finish(run, None)?).await?;
        return Ok(None);
    };
    if g.input.project != current.project || g.protocol != Protocol::Product {
        return Err(Error::Stale);
    }
    if g.state.pending() {
        return Ok(Some(g));
    }
    finish(ctx, &g).await?;
    Ok(None)
}

pub(super) async fn finish(ctx: &Context, g: &Generation) -> Result<(), Error> {
    if g.protocol != Protocol::Product || g.state.pending() {
        return Ok(());
    }
    let current = ctx.db.product(g.input.project).await?;
    let response = match &g.state {
        State::Product(suggestion) => Some(*suggestion.clone()),
        _ => None,
    };
    ctx.db
        .save_product(&current.finish(g.input.run, response)?)
        .await?;
    ctx.changed();
    Ok(())
}

// The caller must persist a product intent before registering a directory.
pub(super) async fn binding(
    ctx: &Context,
    project_id: ProjectId,
    run: RunId,
    cli: &LocalCli,
) -> Result<ProjectId, Error> {
    let db = &ctx.db;
    let catalog = db.catalog().await.map_err(|_| Error::Storage)?;
    let project = catalog
        .project(project_id)
        .filter(|p| !p.archived)
        .ok_or(Error::Stale)?;
    let t3 = if let Some(id) = project.local_t3 {
        id
    } else {
        let path = ctx.profile.join(format!("brief-{run}"));
        tokio::fs::create_dir(&path)
            .await
            .map_err(|_| Error::Storage)?;
        let id = cli
            .register_brief(&path, axiom_providers::PlanningRegistration::Product(run))
            .await
            .map_err(|_| Error::Uncertain)?;
        db.change_catalog(
            catalog.revision,
            Change::Edit(project.id, project.name.clone(), Some(id)),
        )
        .await
        .map_err(|_| Error::Stale)?;
        id
    };
    Ok(t3)
}
