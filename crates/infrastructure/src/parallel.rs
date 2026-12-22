//! Local prerequisite composition and detached validation for scheduled tasks.
use crate::{
    Git,
    candidate::{check_command, prepare_copy, prepare_output, test_writer, validate_copy},
    git::{Mode, canonical, checkout, checkout_paths, line, parse_line, run_git},
};
use axiom_engine::{
    catalog::{Repository, Target},
    feature::{Error, Location, Phase, Run, Worktrees},
    ids::RepositoryId,
    implementation::{Candidate, CandidateOps, CommitId, Evidence, TestCommand},
    parallel::{Contribution, Failure, Pin, Pins, Resources, Suite, Vector, sources},
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn commit(value: String) -> Result<CommitId, Error> {
    value.try_into().map_err(|_| Error::InvalidCandidate)
}

pub async fn pin(repo: &Repository) -> Result<Pin, Error> {
    repo.registration
        .validate()
        .map_err(|_| Error::InvalidInput)?;
    let Target::Local(path) = &repo.registration.target else {
        return Err(Error::Destination);
    };
    if let Some(profile) = &repo.registration.profile {
        crate::check_profiles::current(path, profile).await?;
    }
    checkout(path).await?;
    let branch = format!("refs/heads/{}", repo.registration.base);
    let base = commit(line(path, &["show-ref", "--verify", "--hash", &branch]).await?)?;
    Ok(Pin {
        repository: repo.clone(),
        base,
    })
}

pub(crate) async fn inspect(pins: &Pins, items: &[Contribution]) -> Result<(), Error> {
    for (id, expected) in pins {
        if *id != expected.repository.id || pin(&expected.repository).await? != *expected {
            return Err(Error::Stale);
        }
    }
    for item in items {
        let expected = pins.get(&item.repository).ok_or(Error::Destination)?;
        let run = &item.run;
        if run.repository != expected.path()?
            || run.binding.as_ref() != Some(&item.session)
            || !run.completed()
            || Git.inspect(run).await? != item.candidate
        {
            return Err(Error::InvalidCandidate);
        }
        let base = commit(run.base.clone())?;
        if line(
            expected.path()?,
            &["merge-base", expected.base.as_str(), base.as_str()],
        )
        .await?
            != expected.base.as_str()
        {
            return Err(Error::InvalidCandidate);
        }
    }
    Ok(())
}

// A partial fold can leave a synthetic parent with no worker branch. Keep
// both reported objects reachable even after Git's ordinary object pruning.
// The journal has already recorded the composition intent and inputs.
async fn retain_conflict_tip(dir: &Path, commit: &CommitId) -> Result<(), Error> {
    let tip = commit.as_str();
    let name = format!("refs/axiom/conflicts/{tip}");
    // Older Git can treat a dangling symref as an absent ref even with
    // --no-deref. Probe the ref itself, including a broken first link.
    let (symbolic, _) = run_git(
        dir,
        &["symbolic-ref", "--quiet", "--no-recurse", &name],
        Mode::SymbolicRef,
    )
    .await?;
    if symbolic {
        return Err(Error::Git);
    }
    // Create only. Concurrent joins may already have protected this object.
    // Accept an existing direct ref only when it names the exact same tip.
    if run_git(
        dir,
        &["update-ref", "--no-deref", &name, tip, ""],
        Mode::Isolated,
    )
    .await
    .is_err()
    {
        let saved = line(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname) %(symref)",
                &name,
            ],
        )
        .await?;
        if saved != format!("{name} {tip} ") {
            return Err(Error::Git);
        }
    }
    Ok(())
}

async fn join(pin: &Pin, left: CommitId, right: &CommitId) -> Result<CommitId, Failure> {
    let dir = pin.path()?;
    let (a, b) = (left.as_str(), right.as_str());
    let base = line(dir, &["merge-base", a, b]).await?;
    if base == a {
        return Ok(right.clone());
    }
    if base == b {
        return Ok(left);
    }
    let (clean, tree) =
        run_git(dir, &["merge-tree", "--write-tree", a, b], Mode::MergeTree).await?;
    if !clean {
        retain_conflict_tip(dir, &left).await?;
        retain_conflict_tip(dir, right).await?;
        return Err(Failure::Conflict {
            repository: pin.repository.id,
            left,
            right: right.clone(),
        });
    }
    let tree = commit(parse_line(tree)?)?;
    // Place the synthetic revision one second after its most recent parent.
    let mut timestamp = 0u64;
    for parent in [a, b] {
        let time = line(
            dir,
            &["show", "-s", "--no-show-signature", "--format=%ct", parent],
        )
        .await?;
        timestamp = timestamp.max(time.parse().map_err(|_| Error::InvalidCandidate)?);
    }
    let timestamp = timestamp.checked_add(1).ok_or(Error::InvalidCandidate)?;
    let (_, bytes) = run_git(
        dir,
        &[
            "commit-tree",
            "--no-gpg-sign",
            tree.as_str(),
            "-p",
            a,
            "-p",
            b,
            "-m",
            "Axiom integration",
        ],
        Mode::MergeCommit(timestamp),
    )
    .await?;
    Ok(commit(parse_line(bytes)?)?)
}

/// Merge only the supplied prerequisites. Retain conflicting tips under
/// refs/axiom/conflicts without checking out, resetting or moving a branch.
pub async fn compose(pins: &Pins, items: &[Contribution]) -> Result<Vector, Failure> {
    inspect(pins, items).await?;
    let mut result = Vector::new();
    for (&id, pin) in pins {
        let mut tips = BTreeMap::new();
        for item in items.iter().filter(|v| v.repository == id) {
            if tips.insert(&item.task, &item.candidate.sha).is_some() {
                return Err(Error::InvalidInput.into());
            }
        }
        // An intermediate edit may conflict even though a descendant in the
        // same dependency closure has already resolved it. Merge only maximal
        // commits, preserving task order regardless of Git's output order.
        if tips.len() > 1 {
            let mut args = vec!["merge-base", "--independent"];
            args.extend(tips.values().map(|sha| sha.as_str()));
            let independent = line(pin.path()?, &args).await?;
            let heads: BTreeSet<_> = independent.lines().collect();
            tips.retain(|_, sha| heads.contains(sha.as_str()));
            if tips.is_empty() {
                return Err(Error::InvalidCandidate.into());
            }
        }
        let mut tip = pin.base.clone();
        for other in tips.values() {
            tip = join(pin, tip, other).await?;
        }
        result.insert(id, tip);
    }
    inspect(pins, items).await?;
    Ok(result)
}

fn validate_plan(suite: &Suite) -> Result<&Path, Error> {
    let first = suite.copies.values().next().ok_or(Error::InvalidInput)?;
    let root = first.path.parent().ok_or(Error::InvalidInput)?;
    if suite.copies.keys().ne(suite.vector.keys())
        || suite.copies.keys().ne(suite.pins.keys())
        || suite.resources != Resources::for_run(first, suite.resources.port)
    {
        return Err(Error::InvalidCandidate);
    }
    for (id, run) in &suite.copies {
        if run.repository != suite.pins[id].path()?
            || run.base != suite.vector[id].as_str()
            || run.phase != Phase::Preparing
            || run.path != root.join(run.id.to_string())
            || run.branch != format!("axiom/{}", run.id)
        {
            return Err(Error::InvalidCandidate);
        }
    }
    Ok(root)
}

pub(crate) async fn check_copies(suite: &Suite) -> Result<(), Error> {
    validate_plan(suite)?;
    for dir in [
        suite.resources.output.clone(),
        suite.resources.output.join("tmp"),
    ] {
        if canonical(&dir).await? != dir {
            return Err(Error::Unowned);
        }
    }
    for (id, run) in &suite.copies {
        Git.verify(run).await?;
        // Writer prerequisite copies are read-only. Even ignored files could
        // supply an uncommitted input. Suite checks may create ignored outputs.
        validate_copy(run, suite.vector[id].as_str(), suite.commands.is_empty()).await?;
    }
    Ok(())
}

pub async fn current(suite: &mut Suite, pins: &Pins, items: &[Contribution]) -> bool {
    if !suite.stale
        && (pins != &suite.pins
            || sources(items).as_ref() != Ok(&suite.sources)
            || inspect(pins, items).await.is_err()
            || check_copies(suite).await.is_err())
    {
        suite.stale = true;
    }
    !suite.stale
}

/// Create the recorded ref and its detached verification clone for each input.
/// A writer may have no suite commands and use the clones for reading only.
/// A repeated call cannot overwrite or reuse an earlier checkout.
pub async fn materialize(
    suite: &Suite,
    pins: &Pins,
    items: &[Contribution],
) -> Result<(), Failure> {
    let root = validate_plan(suite)?;
    if pins != &suite.pins
        || sources(items)? != suite.sources
        || suite.stale
        || !suite.evidence.is_empty()
        || compose(pins, items).await? != suite.vector
    {
        return Err(Error::Stale.into());
    }
    for check in &suite.commands {
        if !pins
            .get(&check.repository)
            .is_some_and(|pin| pin.repository.registration.checks.contains(&check.command))
        {
            return Err(Error::InvalidInput.into());
        }
        TestCommand::parse(&check.command)?;
    }
    for run in suite.copies.values() {
        let (repository, resolved_root) = checkout_paths(&run.repository, root).await?;
        if resolved_root != root || repository != run.repository {
            return Err(Error::Unowned.into());
        }
    }
    prepare_output(&suite.resources).await?;
    for run in suite.copies.values() {
        Git.create(run).await?;
        prepare_copy(run, &run.base).await?;
    }
    check_copies(suite).await?;
    inspect(pins, items).await?;
    Ok(())
}

/// Execute only the command whose intent the caller just journaled. The caller
/// must persist the result, including stale evidence, before advancing.
pub async fn check_next(
    suite: &mut Suite,
    pins: &Pins,
    items: &[Contribution],
) -> Result<(), Failure> {
    if !current(suite, pins, items).await {
        return Err(Error::Stale.into());
    }
    let check = suite
        .commands
        .get(suite.evidence.len())
        .ok_or(Error::InvalidInput)?;
    let id = check.repository;
    let pin = pins.get(&id).ok_or(Error::Destination)?;
    if !pin.repository.registration.checks.contains(&check.command) {
        return Err(Error::InvalidInput.into());
    }
    let command = TestCommand::parse(&check.command)?;
    let evidence = check_command(
        &suite.copies[&id],
        &suite.vector[&id],
        &command,
        &suite.resources,
        Some((suite, id)),
        pin.repository
            .registration
            .profile
            .as_ref()
            .map(|p| (p, check.command.as_str())),
    )
    .await?;
    suite.evidence.push(evidence);
    if !current(suite, pins, items).await {
        return Err(Error::Stale.into());
    }
    Ok(())
}

/// Run the existing local feature protocol at its committed prerequisite tip.
/// Its original registration is still pinned separately from this task base.
pub struct WriterGit<'a>(pub &'a Suite, pub RepositoryId);

impl WriterGit<'_> {
    fn base(&self, repository: &Path) -> Result<&CommitId, Error> {
        let registered = self.0.pins.get(&self.1).ok_or(Error::Destination)?;
        if registered.path()? != repository || registered.repository.id != self.1 {
            return Err(Error::Destination);
        }
        if self.0.stale {
            return Err(Error::Stale);
        }
        self.0.vector.get(&self.1).ok_or(Error::InvalidCandidate)
    }

    fn validate(&self, run: &Run) -> Result<(), Error> {
        if self.base(&run.repository)?.as_str() != run.base {
            return Err(Error::InvalidCandidate);
        }
        Ok(())
    }
}

impl Worktrees for WriterGit<'_> {
    async fn resolve(&self, repository: &Path, root: &Path) -> Result<Location, Error> {
        let (repository, root) = checkout_paths(repository, root).await?;
        let base = self.base(&repository)?.to_string();
        let registered = &self.0.pins[&self.1];
        if pin(&registered.repository).await? != *registered {
            return Err(Error::Stale);
        }
        Ok(Location {
            repository,
            root,
            base,
        })
    }
    async fn create(&self, run: &Run) -> Result<(), Error> {
        self.validate(run)?;
        Git.create(run).await
    }
    async fn verify(&self, run: &Run) -> Result<(), Error> {
        self.validate(run)?;
        Git.verify(run).await
    }
    async fn clean(&self, run: &Run) -> Result<(), Error> {
        self.validate(run)?;
        Git.clean(run).await
    }
    async fn remove(&self, run: &Run) -> Result<(), Error> {
        self.validate(run)?;
        Git.remove(run).await
    }
    async fn removed(&self, run: &Run) -> Result<bool, Error> {
        self.validate(run)?;
        Git.removed(run).await
    }
}

impl CandidateOps for WriterGit<'_> {
    async fn commit(&self, run: &Run) -> Result<Candidate, Error> {
        self.validate(run)?;
        Git.commit(run).await
    }
    async fn inspect(&self, run: &Run) -> Result<Candidate, Error> {
        self.validate(run)?;
        Git.inspect(run).await
    }
    async fn check_copy(&self, run: &Run, sha: &CommitId) -> Result<(), Error> {
        self.validate(run)?;
        Git.check_copy(run, sha).await
    }
    async fn test(&self, run: &Run, command: &TestCommand) -> Result<Evidence, Error> {
        self.validate(run)?;
        check_copies(self.0).await?;
        let mut evidence = test_writer(run, command, Some((self.0, self.1))).await?;
        evidence.checkout_changed |= check_copies(self.0).await.is_err();
        Ok(evidence)
    }
}
