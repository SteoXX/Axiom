//! Bridge a product revision to a normal pinned schedule and seal only a
//! current, independently reviewed local delivery. No provider calls here.
use crate::{SqliteJournal, coordination, inspection, parallel, planning, product, scheduler};
use axiom_engine::{
    ids::RequestId,
    planning::Generation,
    product::{
        Error, Product,
        build::{Checkpoint, Phase},
    },
    scheduler::Schedule,
};

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    /// A crash cannot leave a launchable schedule without its product link,
    /// or a consumed grant with no task. No other queue owns these leases.
    pub async fn enqueue_increment(
        &self,
        current: &Product,
        confirmed: bool,
    ) -> Result<Product, Error> {
        let build = current.execution()?;
        let catalog = self.catalog().await.map_err(storage)?;
        let project = catalog.project(current.project).ok_or(Error::Stale)?;
        let settings = self
            .settings(project.id)
            .await
            .map_err(storage)?
            .effective()
            .map_err(storage)?;
        let g = Generation::increment(current, project, settings)?;
        let schedule =
            Schedule::new(&g, Default::default(), confirmed).map_err(|_| Error::Denied)?;
        let repo = g
            .workspace
            .as_ref()
            .and_then(|w| w.registrations.first())
            .ok_or(Error::Stale)?;
        let pin = parallel::pin(repo).await.map_err(|_| Error::Stale)?;
        if Some(&pin.base) != build.base.as_ref() {
            return Err(Error::Stale);
        }
        let batch = current.batch()?.iter().map(|i| i.id.clone()).collect();
        let next = current.transition(|b| {
            b.active = Some(g.input.run);
            b.phase = Phase::Working;
            b.batch = batch;
        })?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        if coordination::paused(&mut tx).await.map_err(storage)? {
            return Err(Error::Denied);
        }
        product::append(&mut tx, &next).await?;
        planning::persist(&mut tx, &g)
            .await
            .map_err(|_| Error::Stale)?;
        scheduler::enqueue_pinned(
            &mut tx,
            RequestId::new(),
            &schedule,
            Some([(repo.id, pin)].into()),
        )
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(next)
    }

    /// The ordinary delivery preview rechecks the full worktree graph, check
    /// vectors and findings. Publication and remote access are not requested.
    pub async fn reserve_checkpoint(&self, current: &Product) -> Result<Product, Error> {
        let build = current.execution()?;
        let run = build.active.ok_or(Error::Stale)?;
        if build.phase != Phase::Reviewing || build.pending.is_some() {
            return Err(Error::Stale);
        }
        let releases = self
            .delivery_candidates(run)
            .await
            .map_err(|_| Error::Stale)?;
        let [release] = releases.as_slice() else {
            return Err(Error::Denied);
        };
        if release.block.is_some()
            || Some(release.repository) != build.repository
            || Some(&release.base) != build.base.as_ref()
        {
            return Err(Error::Denied);
        }
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let review = inspection::journal::latest(&mut tx, run)
            .await
            .map_err(storage)?
            .ok_or(Error::Denied)?;
        let candidate = review.candidate();
        if !review.clear()
            || candidate.sequence != release.sequence
            || candidate.vector.get(&release.repository) != Some(&release.head)
            || coordination::paused(&mut tx).await.map_err(storage)?
        {
            return Err(Error::Denied);
        }
        inspection::journal::guard(&mut tx, candidate)
            .await
            .map_err(|_| Error::Stale)?;
        let checks = candidate
            .checks
            .iter()
            .map(|c| c.check.command.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let next = current.transition(|b| {
            b.phase = Phase::Checkpointing;
            b.pending = Some(Checkpoint {
                increments: b.batch.clone(),
                run,
                head: release.head.clone(),
                checks: checks.into_iter().collect(),
                sequence: release.sequence,
                review: review.revision,
            });
        })?;
        product::append(&mut tx, &next).await?;
        tx.commit().await.map_err(storage)?;
        Ok(next)
    }
}
