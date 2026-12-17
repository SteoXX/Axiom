//! Per-repository publication of a verified, pinned local schedule.
use crate::SqliteJournal;
use axiom_engine::{
    delivery::publication::{Block, Destination, Effect, Remote},
    feature::Error,
    ids::{OperationId, RepositoryId, RunId},
    implementation::CommitId,
};
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU64, path::Path};

/// One non-cloneable capability, created only after the intent commits.
/// A caller cannot turn a persisted receipt into fresh dispatch authority.
pub struct Grant<'a> {
    db: &'a SqliteJournal,
    root: &'a Path,
    release: &'a Release,
    intent: &'a Publication,
    before: &'a Remote,
    effect: Effect,
}

impl Grant<'_> {
    pub fn root(&self) -> &Path {
        self.root
    }
    pub fn destination(&self) -> &Destination {
        &self.intent.destination
    }
    pub fn before(&self) -> &Remote {
        self.before
    }
    pub fn effect(&self) -> Effect {
        self.effect
    }

    pub(crate) async fn recheck(&self) -> Result<(), Error> {
        self.db.validate_release(self.release).await?;
        if !self
            .db
            .publications(self.release.run)
            .await?
            .iter()
            .any(|row| row == self.intent)
        {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

pub trait Publisher {
    fn observe(
        &self,
        root: &Path,
        dest: &Destination,
    ) -> impl Future<Output = Result<Remote, Error>>;
    /// Return Uncertain for every missing or ambiguous acknowledgement.
    /// Other errors must establish that no external effect was attempted.
    fn apply(&self, grant: Grant<'_>) -> impl Future<Output = Result<(), Error>>;
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum State {
    Pending(Effect),
    Observed(Effect),
    Blocked(Block),
    Merged,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Publication {
    pub revision: i64,
    pub sequence: i64,
    pub operation: OperationId,
    pub destination: Destination,
    pub state: State,
    pub remote: Option<Remote>,
    pub authorized: bool,
    pub pr: Option<NonZeroU64>,
    expected_branch: Option<CommitId>,
}

impl Publication {
    pub fn pending(&self) -> bool {
        matches!(self.state, State::Pending(_))
    }
}

mod journal;
mod policy;
use crate::inspection::candidate;
use axiom_engine::{
    delivery::{
        Target,
        publication::{Decision, decide, observed},
    },
    inspection::Candidate,
};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub run: RunId,
    pub repository: RepositoryId,
    pub sequence: i64,
    pub base: CommitId,
    pub head: CommitId,
    pub base_branch: String,
    pub review_required: bool,
    pub block: Option<Block>,
    pub auto_merge: bool,
}

fn storage<T>(_: T) -> Error {
    Error::Storage
}

impl Publication {
    fn authorized(release: &Release, target: Target, old: Option<Self>) -> Result<Self, Error> {
        if target.base() != release.base_branch || !target.note().is_empty() {
            return Err(Error::Destination);
        }
        let destination = Destination {
            run: release.run,
            repository: release.repository,
            target,
            base: release.base.clone(),
            head: release.head.clone(),
        };
        if let Some(record) = &old {
            if record.pending() {
                return Err(Error::Busy);
            }
            if record.destination.target != destination.target
                || record.destination.base != destination.base
            {
                return Err(Error::Destination);
            }
            if record.state == State::Merged {
                return Err(Error::Stale);
            }
        }
        Ok(Self {
            revision: old.as_ref().map_or(0, |p| p.revision),
            sequence: release.sequence,
            operation: OperationId::new(),
            destination,
            state: State::Blocked(Block::Unknown),
            remote: None,
            authorized: true,
            pr: old.as_ref().and_then(|p| p.pr),
            expected_branch: old.and_then(|p| p.expected_branch),
        })
    }

    fn remember(&mut self, remote: Remote) {
        if let Some(pr) = &remote.pull
            && pr.head == self.destination.head
            && self.pr.is_none()
        {
            self.pr = Some(pr.number);
        }
        if remote.branch.as_ref() == Some(&self.destination.head) {
            self.expected_branch = Some(self.destination.head.clone());
        }
        self.remote = Some(remote);
    }

    fn acknowledge(&mut self, remote: Remote) {
        if let State::Pending(effect) = self.state
            && observed(effect, &self.destination, &remote, self.pr)
        {
            self.state = if effect == Effect::Merge {
                State::Merged
            } else {
                State::Observed(effect)
            };
        }
        self.remember(remote);
    }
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
        for id in candidate.changes.keys() {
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
        forge: &impl Publisher,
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
        let mut record = Publication::authorized(release, target, old)?;
        let root = self.publication_root(run, release.repository).await?;
        self.validate_release(release).await?;
        for _ in 0..3 {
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
                    self.save_publication(&mut record).await?;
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
                record.expected_branch.as_ref(),
                record.pr,
            );
            record.operation = OperationId::new();
            record.state = match decision {
                Decision::Apply(effect) => State::Pending(effect),
                Decision::Blocked(reason) => State::Blocked(reason),
                Decision::Merged => State::Merged,
            };
            record.remember(remote.clone());
            journal::append(&mut tx, &mut record).await?;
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
                    self.save_publication(&mut record).await?;
                    return Ok(record);
                }
                Ok(()) => {}
            }
            let Ok(remote) = forge.observe(&root, &record.destination).await else {
                return Ok(record);
            };
            record.acknowledge(remote);
            self.save_publication(&mut record).await?;
            if record.pending() || record.state == State::Merged {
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
        forge: &impl Publisher,
    ) -> Result<Publication, Error> {
        let mut record = self
            .publications(run)
            .await?
            .into_iter()
            .find(|p| p.destination.repository == repository)
            .ok_or(Error::Stale)?;
        let root = self.publication_root(run, repository).await?;
        let remote = forge.observe(&root, &record.destination).await?;
        if record.pending() {
            record.acknowledge(remote);
        } else if record.state != State::Merged {
            let decision = self.current_decision(&record, &remote).await;
            record.state = match decision {
                Ok(Decision::Blocked(b)) => State::Blocked(b),
                Ok(Decision::Merged) => State::Merged,
                Ok(Decision::Apply(_)) if remote.pull.is_some() => State::Observed(Effect::Create),
                Ok(Decision::Apply(_))
                    if remote.branch.as_ref() == Some(&record.destination.head) =>
                {
                    State::Observed(Effect::Push)
                }
                Ok(Decision::Apply(_)) => State::Blocked(Block::Unknown),
                Err(_) => State::Blocked(Block::Stale),
            };
            record.remember(remote);
        }
        self.save_publication(&mut record).await?;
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
            p.expected_branch.as_ref(),
            p.pr,
        ))
    }
}
