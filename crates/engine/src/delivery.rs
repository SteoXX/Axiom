//! Standalone draft delivery and [publication] of integrated candidates.
//! A missing receipt is resolved by reading the original destination.
pub mod publication;
pub mod publisher;

use crate::{
    feature::{Error, Journal, Run},
    implementation::{CandidateOps, CommitId, Stage, inspect_local},
};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Fields")]
pub struct Target {
    repository: String,
    base: String,
    title: String,
    note: String,
}

#[derive(Deserialize)]
struct Fields {
    repository: String,
    base: String,
    title: String,
    // Early v4 journals recorded publication intent before optional notes.
    #[serde(default)]
    note: String,
}

impl TryFrom<Fields> for Target {
    type Error = &'static str;
    fn try_from(value: Fields) -> Result<Self, Self::Error> {
        Self::parse(&value.repository, &value.base, &value.title)
            .and_then(|t| t.with_note(&value.note))
            .map_err(|_| "invalid destination")
    }
}

fn component(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        && !value.contains("..")
        && !value.ends_with('.')
        && !value.ends_with(".lock")
}

impl Target {
    pub fn parse(repository: &str, base: &str, title: &str) -> Result<Self, Error> {
        let (owner, name) = repository.split_once('/').ok_or(Error::Destination)?;
        if owner.len() > 39
            || !component(owner)
            || owner.contains(['.', '_'])
            || owner.ends_with('-')
            || name.len() > 100
            || !component(name)
            || name.ends_with(".git")
            || base.len() > 200
            || !base.split('/').all(component)
            || title.is_empty()
            || title.len() > 200
            || title.trim() != title
            || title.chars().any(char::is_control)
        {
            return Err(Error::Destination);
        }
        Ok(Self {
            repository: repository.into(),
            base: base.into(),
            title: title.into(),
            note: String::new(),
        })
    }

    pub fn with_note(mut self, note: &str) -> Result<Self, Error> {
        if note.len() > 1024 || note.chars().any(|c| c.is_control() && c != '\n') {
            return Err(Error::InvalidInput);
        }
        self.note = note.to_owned();
        Ok(self)
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }
    pub fn base(&self) -> &str {
        &self.base
    }
    pub fn title(&self) -> &str {
        &self.title
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Pushing,
    Creating,
    Open(NonZeroU64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    pub target: Target,
    pub head: CommitId,
    pub state: State,
}

impl Delivery {
    pub fn url(&self) -> Option<String> {
        match self.state {
            State::Open(number) => Some(format!(
                "https://github.com/{}/pull/{number}",
                self.target.repository
            )),
            _ => None,
        }
    }

    pub fn pending(&self) -> bool {
        !matches!(self.state, State::Open(_))
    }

    /// The public summary deliberately omits the private brief, local command,
    /// output, paths and provider identifiers. Criteria are literal text.
    pub fn body(&self, run: &Run) -> Result<String, Error> {
        let task = run.implementation.as_ref().ok_or(Error::InvalidCandidate)?;
        let check = task
            .evidence
            .as_ref()
            .filter(|e| e.exit == Some(0) && !e.checkout_changed)
            .ok_or(Error::InvalidCandidate)?;
        if task.candidate.as_ref().map(|c| &c.sha) != Some(&self.head) {
            return Err(Error::InvalidCandidate);
        }
        let literal = |value: &str| {
            value
                .lines()
                .map(|line| format!("    {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let criteria = literal(&task.request.criteria);
        let note = if self.target.note.trim().is_empty() {
            String::new()
        } else {
            format!(
                "\n\n## Operator verification notes\n\n{}",
                literal(self.target.note())
            )
        };
        Ok(format!(
            "## Acceptance criteria\n\n{criteria}\n\n## Verification\n\n- Base commit `{}`\n- Reviewed head `{}`\n- Required local check passed on a clean detached copy of this head (exit 0, {} ms).\n- The operator confirmed the criteria and diff before publication.{note}\n\nOpened by Axiom for inspection. No automatic merge.",
            run.base, self.head, check.duration_ms
        ))
    }
}

impl Run {
    pub fn verified_head(&self) -> Option<&CommitId> {
        let task = self.implementation.as_ref()?;
        let check = task.evidence.as_ref()?;
        if self.completed()
            && task.stage == Stage::Passed
            && check.exit == Some(0)
            && !check.checkout_changed
            && check.directory == self.check_path()
        {
            Some(&task.candidate.as_ref()?.sha)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Missing,
    Pushed,
    Open(NonZeroU64),
}

/// Conflicting repositories, commits or pull requests must return Destination.
/// Only an exact match for the saved operation may be reported as Open.
pub trait Forge {
    fn inspect(
        &self,
        run: &Run,
        delivery: &Delivery,
    ) -> impl Future<Output = Result<Remote, Error>>;
    fn push(&self, run: &Run, delivery: &Delivery) -> impl Future<Output = Result<(), Error>>;
    fn create(&self, run: &Run, delivery: &Delivery) -> impl Future<Output = Result<(), Error>>;
}

async fn reserve(
    journal: &impl Journal,
    git: &impl CandidateOps,
    run: &mut Run,
    delivery: &Delivery,
) -> Result<(), Error> {
    let current = inspect_local(journal, git).await?.ok_or(Error::Stale)?;
    if current != *run || current.verified_head() != Some(&delivery.head) {
        return Err(Error::Stale);
    }
    record(journal, run, delivery.clone()).await
}

async fn record(journal: &impl Journal, run: &mut Run, delivery: Delivery) -> Result<(), Error> {
    run.delivery = Some(delivery);
    run.revision += 1;
    journal.append(run).await
}

/// Called only after explicit approval of the displayed criteria, target and SHA.
pub async fn publish(
    journal: &impl Journal,
    git: &impl CandidateOps,
    forge: &impl Forge,
    expected: i64,
    target: Target,
    head: &CommitId,
) -> Result<Run, Error> {
    let mut run = inspect_local(journal, git).await?.ok_or(Error::Stale)?;
    if run.revision != expected || run.verified_head() != Some(head) || run.delivery.is_some() {
        return Err(Error::Stale);
    }
    if target.base == run.branch {
        return Err(Error::Destination);
    }
    let delivery = Delivery {
        target,
        head: head.clone(),
        state: State::Pushing,
    };
    if forge.inspect(&run, &delivery).await? != Remote::Missing {
        return Err(Error::Destination);
    }
    reserve(journal, git, &mut run, &delivery).await?;
    // Even a failed client can have completed the write. Only readback counts.
    let _receipt = forge.push(&run, &delivery).await;
    reconcile(journal, git, forge, run.revision).await
}

/// Reopening the UI never calls this automatically. Reconciliation may proceed
/// from an attested push to the previously authorized create, exactly once.
pub async fn reconcile(
    journal: &impl Journal,
    git: &impl CandidateOps,
    forge: &impl Forge,
    expected: i64,
) -> Result<Run, Error> {
    let mut run = journal
        .current()
        .await?
        .filter(|r| r.revision == expected)
        .ok_or(Error::Stale)?;
    let mut delivery = run.delivery.clone().ok_or(Error::InvalidInput)?;
    if !delivery.pending() {
        return Ok(run);
    }
    let mut remote = forge.inspect(&run, &delivery).await?;
    if delivery.state == State::Pushing && remote == Remote::Pushed {
        delivery.state = State::Creating;
        reserve(journal, git, &mut run, &delivery).await?;
        let _receipt = forge.create(&run, &delivery).await;
        remote = forge.inspect(&run, &delivery).await?;
    }
    record_receipt(journal, run, delivery, remote).await
}

/// Read only the original delivery. A confirmed push leaves the follow-on
/// draft creation for an explicit reconciliation command.
pub async fn recover_receipt(
    journal: &impl Journal,
    forge: &impl Forge,
    expected: i64,
) -> Result<Run, Error> {
    let run = journal
        .current()
        .await?
        .filter(|r| r.revision == expected)
        .ok_or(Error::Stale)?;
    let delivery = run.delivery.clone().ok_or(Error::InvalidInput)?;
    if !delivery.pending() {
        return Ok(run);
    }
    let remote = forge.inspect(&run, &delivery).await?;
    if delivery.state == State::Pushing && remote == Remote::Pushed {
        return Ok(run);
    }
    record_receipt(journal, run, delivery, remote).await
}

async fn record_receipt(
    journal: &impl Journal,
    mut run: Run,
    mut delivery: Delivery,
    remote: Remote,
) -> Result<Run, Error> {
    match (delivery.state, remote) {
        (State::Creating, Remote::Open(number)) => {
            delivery.state = State::Open(number);
            record(journal, &mut run, delivery).await?;
            Ok(run)
        }
        (_, Remote::Open(_)) => Err(Error::Destination),
        _ => Err(Error::Uncertain),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_github_destination_to_an_explicit_slug_ref_and_one_line_title() {
        let valid = Target::parse(
            "Org-1/Reports_Demo",
            "release/test-1.0",
            "Include both dates",
        )
        .unwrap();
        assert_eq!(valid.repository(), "Org-1/Reports_Demo");
        for slug in [
            "owner",
            "../repo",
            "host/owner/repo",
            "org/name.git",
            "org/repo#1",
            "org/repo?x",
        ] {
            assert!(Target::parse(slug, "main", "Title").is_err());
        }
        for base in [
            "",
            "-x",
            "../main",
            "topic//name",
            "foo.lock",
            "ma in",
            "main:other",
        ] {
            assert!(Target::parse("org/repo", base, "Title").is_err());
        }
        assert!(Target::parse("org/repo", "main", "Bad\nTitle").is_err());
    }
}
