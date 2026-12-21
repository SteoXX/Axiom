//! Per-repository publication of a verified, pinned local schedule.
use crate::SqliteJournal;
use axiom_engine::{
    delivery::publication::{Block, Destination, Effect, Remote},
    feature::Error,
    ids::{OperationId, RepositoryId, RequestId, RunId},
};

use std::path::Path;

/// One non-cloneable capability, created only after the intent commits.
/// A caller cannot turn a persisted receipt into fresh dispatch authority.
pub struct Grant<'a> {
    db: &'a SqliteJournal,
    root: &'a Path,
    release: &'a Release,
    intent: &'a Publication,
    candidate: &'a Candidate,
    before: &'a Remote,
    effect: Effect,
}

impl<'a> Grant<'a> {
    pub fn root(&self) -> &'a Path {
        self.root
    }
    pub fn destination(&self) -> &'a Destination {
        &self.intent.destination
    }
    pub fn before(&self) -> &Remote {
        self.before
    }
    pub fn effect(&self) -> Effect {
        self.effect
    }

    /// Rebuild before reading the remote. After that wait, verify the
    /// persisted intent and effective authority in one short local snapshot.
    /// No transaction spans a remote read or write.
    pub async fn dispatch(
        self,
        read: impl Future<Output = Result<Remote, Error>>,
        write: impl Future<Output = Result<(), Error>>,
    ) -> Result<(), Error> {
        dispatch_current(
            self.before,
            async {
                if self.db.validate_release(self.release).await? != *self.candidate {
                    return Err(Error::Stale);
                }
                Ok(())
            },
            read,
            self.confirm(),
            write,
        )
        .await
    }

    async fn confirm(&self) -> Result<(), Error> {
        let mut tx = self.db.pool.begin().await.map_err(storage)?;
        if !journal::list(&mut tx, self.release.run)
            .await?
            .iter()
            .any(|row| row == self.intent)
        {
            return Err(Error::Stale);
        }
        let policy = policy::load(&mut tx, self.candidate).await?;
        if policy.release(self.candidate, self.release.repository)? != *self.release
            || decide(
                &policy.evidence(self.candidate, self.intent.authorized),
                self.destination(),
                self.before,
                self.intent.expected_branch(),
                self.intent.pr,
            ) != Decision::Apply(self.effect)
        {
            return Err(Error::Stale);
        }
        tx.commit().await.map_err(storage)
    }
}

// Poll the final read only after the potentially expensive local rebuild.
// Creation accepts a branch name, so recheck its exact head immediately
// before polling the write. Only a dispatched write can be uncertain.
pub(crate) async fn dispatch_current(
    before: &Remote,
    rebuild: impl Future<Output = Result<(), Error>>,
    read: impl Future<Output = Result<Remote, Error>>,
    consent: impl Future<Output = Result<(), Error>>,
    write: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    rebuild.await?;
    if read.await? != *before {
        return Err(Error::Stale);
    }
    consent.await?;
    write.await.map_err(|_| Error::Uncertain)
}

pub use axiom_engine::delivery::{
    publication::{Publication, Release, State},
    publisher::Publisher,
};
mod journal;
mod policy;
use crate::inspection::candidate;
use axiom_engine::{
    delivery::{
        Target,
        publication::{Decision, decide},
    },
    inspection::Candidate,
};
use std::path::PathBuf;

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl SqliteJournal {
    /// This read does not contact GitHub. All returned rows are historical
    /// observations until checked against a new local preview and remote read.
    pub async fn publications(&self, run: RunId) -> Result<Vec<Publication>, Error> {
        journal::list(&mut *self.pool.acquire().await.map_err(storage)?, run).await
    }

    pub async fn delivery_candidates(&self, run: RunId) -> Result<Vec<Release>, Error> {
        let (candidate, missing) = candidate::build(self, run).await?;
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let policy = policy::load(&mut tx, &candidate).await?;
        let mut releases = vec![];
        for (id, change) in &candidate.changes {
            if change.diff.is_empty() {
                continue;
            }
            let mut release = policy.release(&candidate, *id)?;
            if !missing.is_empty() {
                release.block = Some(Block::Checks)
            }
            releases.push(release);
        }
        Ok(releases)
    }

    async fn publication_root(&self, run: RunId, id: RepositoryId) -> Result<PathBuf, Error> {
        let pins = self.pins(run).await?.ok_or(Error::Stale)?;
        Ok(pins.get(&id).ok_or(Error::Stale)?.path()?.to_owned())
    }

    /// The caller explicitly authorizes one exact destination and preview.
    /// No operation can retry within a call. A pending action needs readback.
    pub async fn publish(
        &self,
        release: &Release,
        target: Target,
        request: RequestId,
        expected: Option<i64>,
        forge: &impl for<'a> Publisher<Grant<'a>>,
    ) -> Result<Publication, Error> {
        if release.block.is_some() {
            return Err(Error::InvalidCandidate);
        }
        let run = release.run;
        let old = self
            .publications(run)
            .await?
            .into_iter()
            .find(|p| p.destination.repository == release.repository);
        if old.as_ref().map(|p| p.revision) != expected {
            return Err(Error::Stale);
        }
        let mut record = Publication::authorized(release, target, old)?;
        let root = self.publication_root(run, release.repository).await?;
        self.validate_release(release).await?;
        for step in 0..3 {
            let command = if step == 0 { request } else { RequestId::new() };
            let remote = match forge.observe(&root, &record.destination).await {
                Ok(remote) => remote,
                Err(error) => {
                    if error == Error::Destination && record.revision == 0 {
                        return Err(error);
                    }
                    record.state = State::Blocked(if error == Error::Destination {
                        Block::Stale
                    } else {
                        Block::Unknown
                    });
                    record.remote = None;
                    self.save_publication(&mut record, command).await?;
                    return Ok(record);
                }
            };
            let candidate = self.validate_release(release).await?;
            let mut tx = self
                .pool
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(storage)?;
            let policy = policy::load(&mut tx, &candidate).await?;
            if policy.release(&candidate, release.repository)? != *release {
                return Err(Error::Stale);
            }
            let decision = decide(
                &policy.evidence(&candidate, record.authorized),
                &record.destination,
                &remote,
                record.expected_branch(),
                record.pr,
            );
            record.operation = OperationId::new();
            record.state = decision.into();
            record.remember(remote.clone());
            journal::append(&mut tx, &mut record, command).await?;
            self.record_input(&mut tx, run).await.map_err(storage)?;
            tx.commit().await.map_err(storage)?;
            let Decision::Apply(effect) = decision else {
                return Ok(record);
            };
            match forge
                .apply(Grant {
                    db: self,
                    root: &root,
                    release,
                    intent: &record,
                    candidate: &candidate,
                    before: &remote,
                    effect,
                })
                .await
            {
                // Only a positively unsent preflight failure may retire the intent.
                Err(Error::Uncertain) => return Ok(record),
                Err(error) => {
                    record.state = State::Blocked(match error {
                        Error::Destination | Error::Stale | Error::InvalidCandidate => Block::Stale,
                        _ => Block::Unknown,
                    });
                    self.save_publication(&mut record, RequestId::new()).await?;
                    return Ok(record);
                }
                Ok(()) => {}
            }
            let Ok(remote) = forge.observe(&root, &record.destination).await else {
                return Ok(record);
            };
            record.acknowledge(remote);
            if record.pending() {
                return Ok(record);
            }
            self.save_publication(&mut record, RequestId::new()).await?;
            if record.state == State::Merged {
                return Ok(record);
            }
        }
        Ok(record)
    }

    async fn validate_release(&self, release: &Release) -> Result<Candidate, Error> {
        let (candidate, missing) = candidate::build(self, release.run).await?;
        if !missing.is_empty() || candidate.validate().is_err() {
            return Err(Error::InvalidCandidate);
        }
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let policy = policy::load(&mut tx, &candidate).await?;
        if policy.release(&candidate, release.repository)? != *release {
            return Err(Error::Stale);
        }
        Ok(candidate)
    }

    /// Reads the original repository even when local evidence has expired.
    /// Receipt recovery must not depend on retaining a valid merge candidate.
    pub async fn refresh_publication(
        &self,
        run: RunId,
        repository: RepositoryId,
        request: RequestId,
        expected: Option<i64>,
        forge: &impl for<'a> Publisher<Grant<'a>>,
    ) -> Result<Publication, Error> {
        let mut record = self
            .publications(run)
            .await?
            .into_iter()
            .find(|p| p.destination.repository == repository)
            .ok_or(Error::Stale)?;
        if Some(record.revision) != expected {
            return Err(Error::Stale);
        }
        let root = self.publication_root(run, repository).await?;
        let remote = forge.observe(&root, &record.destination).await?;
        if record.pending() {
            record.acknowledge(remote);
            // Do not advance the revision of an in-flight grant on a negative read.
            if record.pending() {
                return Ok(record);
            }
        } else if record.state != State::Merged {
            let decision = self.current_decision(&record, &remote).await;
            record.decide_refresh(remote, decision);
        } else {
            return Ok(record);
        }
        self.save_publication(&mut record, request).await?;
        Ok(record)
    }

    async fn current_decision(&self, p: &Publication, remote: &Remote) -> Result<Decision, Error> {
        let (c, missing) = candidate::build(self, p.destination.run).await?;
        if c.sequence != p.sequence || !missing.is_empty() {
            return Err(Error::Stale);
        }
        let policy = policy::load(&mut *self.pool.acquire().await.map_err(storage)?, &c).await?;
        Ok(decide(
            &policy.evidence(&c, p.authorized),
            &p.destination,
            remote,
            p.expected_branch(),
            p.pr,
        ))
    }
}
