use super::*;
use crate::ids::OperationId;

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

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

impl From<Decision> for State {
    fn from(decision: Decision) -> Self {
        match decision {
            Decision::Apply(effect) => State::Pending(effect),
            Decision::Blocked(reason) => State::Blocked(reason),
            Decision::Merged => State::Merged,
        }
    }
}

impl Publication {
    pub fn pending(&self) -> bool {
        matches!(self.state, State::Pending(_))
    }

    pub fn expected_branch(&self) -> Option<&CommitId> {
        self.expected_branch.as_ref()
    }

    pub fn authorized(release: &Release, target: Target, old: Option<Self>) -> Result<Self, Error> {
        if release.block.is_some() {
            return Err(Error::InvalidCandidate);
        }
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
            if record.destination.run != destination.run
                || record.destination.repository != destination.repository
                || record.destination.target != destination.target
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

    pub fn remember(&mut self, remote: Remote) {
        if let Some(pr) = &remote.pull
            // The PR may first appear after the previous push while CI
            // was pending. Pin it before dispatching an authorized update.
            && (pr.head == self.destination.head ||
                (self.expected_branch.as_ref()==Some(&pr.head)
                && remote.branch.as_ref()==Some(&pr.head)
                && remote.base==self.destination.base))
            && self.pr.is_none()
        {
            self.pr = Some(pr.number);
        }
        if remote.branch.as_ref() == Some(&self.destination.head) {
            self.expected_branch = Some(self.destination.head.clone());
        }
        self.remote = Some(remote);
    }

    /// Ignore inconclusive reads entirely. The next read must still reconcile
    /// the original intent against its original PR and branch lease.
    pub fn acknowledge(&mut self, remote: Remote) {
        let State::Pending(effect) = self.state else {
            return;
        };
        if !observed(effect, &self.destination, &remote, self.pr) {
            return;
        }
        self.state = if remote
            .pull
            .as_ref()
            .is_some_and(|p| p.state == PullState::Merged)
        {
            State::Merged
        } else {
            State::Observed(effect)
        };
        self.remember(remote);
    }

    /// A read-only refresh may record existing effects but never start one.
    pub fn decide_refresh(&mut self, remote: Remote, decision: Result<Decision, Error>) {
        if self.pending() || self.state == State::Merged {
            return;
        }
        self.state = match decision {
            Ok(Decision::Blocked(b)) => State::Blocked(b),
            Ok(Decision::Merged) => State::Merged,
            Ok(Decision::Apply(_))
                if observed(Effect::Create, &self.destination, &remote, self.pr) =>
            {
                State::Observed(Effect::Create)
            }
            Ok(Decision::Apply(Effect::Push)) => State::Blocked(Block::Stale),
            Ok(Decision::Apply(_)) if remote.branch.as_ref() == Some(&self.destination.head) => {
                State::Observed(Effect::Push)
            }
            Ok(Decision::Apply(_)) => State::Blocked(Block::Unknown),
            Err(_) => State::Blocked(Block::Stale),
        };
        self.remember(remote);
    }
}
