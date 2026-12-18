//! Inspect existing local leases before admitting new work. Only the original
//! grant can start an attempt. A failed inspection leaves its lease in place.
use crate::{Context, scheduler};
use axiom_engine::{linked::Target, scheduler::Error};
use axiom_infrastructure::worker::{self, Step};

pub async fn startup(ctx: &Context) -> Result<(), Error> {
    let mut leases = ctx.db.active().await?;
    leases.retain(|l| l.scopes_valid() && l.task.target == Target::Local);
    if leases.is_empty() || ctx.stopping() || ctx.paused().await {
        return Ok(());
    }
    let Ok(cli) = scheduler::worker().await else {
        // The regular coordinator reports an unavailable provider. It cannot
        // reserve anything until the provider is available again.
        return Ok(());
    };
    for launch in leases {
        if ctx.stopping() || ctx.paused().await {
            break;
        }
        let result = worker::drive(&ctx.db, &launch, cli.clone(), Step::Inspect)
            .await
            .map_err(scheduler::worker_error);
        if result == Err(Error::Storage) {
            return Err(Error::Storage);
        }
        ctx.driver()
            .record(launch.generation.input.run, launch.lease.operation, result);
        ctx.changed();
    }
    Ok(())
}
