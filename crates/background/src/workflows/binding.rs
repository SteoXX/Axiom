//! Register a fresh planning root once. Never send the user's checkout to
//! project add and never use a guessed project after a lost acknowledgement.
use crate::Context;
use axiom_engine::{
    catalog::{Change, Target},
    clarification::ProjectId,
    ids::RunId,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingError {
    Changed,
    Unavailable,
    Unconfirmed,
}

pub(super) async fn bind(ctx: &Context, revision: i64, id: ProjectId) -> Result<(), BindingError> {
    use BindingError::*;
    let cli = super::provider().await.map_err(|_| Unavailable)?;
    cli.check_brief_registration()
        .await
        .map_err(|_| Unavailable)?;
    let catalog = ctx.db.catalog().await.map_err(|_| Unavailable)?;
    let project = catalog
        .project(id)
        .filter(|p| {
            catalog.revision == revision
                && !catalog.busy(id)
                && !p.archived
                && p.local_t3.is_none()
                && !p.repositories.is_empty()
                && p.repositories
                    .iter()
                    .all(|repo| matches!(repo.registration.target, Target::Local(_)))
        })
        .ok_or(Changed)?;
    if ctx.stopping() || ctx.paused().await {
        return Err(Unavailable);
    }
    let run = RunId::parse(&id.to_string()).map_err(|_| Changed)?;
    let path = ctx.profile.join(format!("planning-{id}"));
    // The transport request has been claimed. Persist this project-specific
    // intent before the effect, even if the client drops its response channel.
    let directory = path.clone();
    tokio::task::spawn_blocking(move || {
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&directory).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Unconfirmed
            } else {
                Unavailable
            }
        })?;
        #[cfg(unix)]
        std::fs::File::open(directory.parent().ok_or(Unconfirmed)?)
            .and_then(|parent| parent.sync_all())
            .map_err(|_| Unconfirmed)?;
        Ok(())
    })
    .await
    .map_err(|_| Unconfirmed)??;
    let original = cli
        .register_brief(&path, run)
        .await
        .map_err(|_| Unconfirmed)?;
    ctx.db
        .change_catalog(
            revision,
            Change::Edit(id, project.name.clone(), Some(original)),
        )
        .await
        .map_err(|_| Unconfirmed)?;
    Ok(())
}
