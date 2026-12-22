//! Recheck approval outside journal transactions, both at the source and on
//! the detached copy. A changed input needs a new, explicit catalog edit.
use crate::discovery;
use axiom_engine::{
    checks::{Availability, Definition, Profile},
    feature::Error,
    implementation::TestCommand,
    parallel::Suite,
};
use std::{path::Path, sync::atomic::AtomicBool};

fn compare(root: &Path, profile: &Profile, saving: bool) -> Result<Profile, Error> {
    let mut current = discovery::scan(root, &AtomicBool::new(false)).map_err(|_| Error::Stale)?;
    if profile.incomplete || current.incomplete {
        return Err(Error::Stale);
    }
    let expected = &profile.inputs;
    if current
        .inputs
        .iter()
        .any(|(path, hash)| expected.get(path) != Some(hash))
    {
        return Err(Error::Stale);
    }
    current.checks.clone_from(&profile.checks);
    discovery::bind(root, &mut current).map_err(|_| Error::Stale)?;
    if expected
        .iter()
        .any(|(path, hash)| current.inputs.get(path) != Some(hash))
        || (!saving && &current.inputs != expected)
    {
        return Err(Error::Stale);
    }
    Ok(current)
}

pub(crate) fn approve(root: &Path, profile: &mut Profile, revision: i64) -> Result<(), Error> {
    profile.inputs = compare(root, profile, true)?.inputs;
    profile.revision = revision;
    Ok(())
}

pub async fn current(root: &Path, profile: &Profile) -> Result<(), Error> {
    let (root, profile) = (root.to_owned(), profile.clone());
    tokio::task::spawn_blocking(move || compare(&root, &profile, false).map(drop))
        .await
        .map_err(|_| Error::Storage)?
}

pub(crate) async fn invocation<'a>(
    root: &Path,
    command: &TestCommand,
    approval: Option<(&'a Profile, &str)>,
    suite: Option<&Suite>,
) -> Result<Option<&'a Definition>, Error> {
    let Some((profile, key)) = approval else {
        return Ok(None);
    };
    let definition = profile.lookup(key).ok_or(Error::Stale)?;
    if profile.revision <= 0 || !profile.valid() || TestCommand::parse(key)? != *command {
        return Err(Error::Stale);
    }
    current(root, profile).await?;
    if !definition.compatible() || matches!(definition.availability, Availability::Missing(_)) {
        return Err(Error::TestUnavailable);
    }
    for id in &definition.dependencies {
        let satisfied = suite.is_some_and(|s| {
            let Some(next) = s.commands.get(s.evidence.len()) else {
                return false;
            };
            s.commands
                .iter()
                .zip(&s.evidence)
                .enumerate()
                .any(|(i, (check, receipt))| {
                    check.repository == next.repository
                        && profile.lookup(&check.command).is_some_and(|c| c.id == *id)
                        && receipt.passed_in(&s.copies[&next.repository])
                        && (s.verdicts.is_empty() || s.verdicts.get(i) == Some(&true))
                })
        });
        if !satisfied {
            return Err(Error::TestUnavailable);
        }
    }
    Ok(Some(definition))
}

/// Check tool and directory availability before reserving any worker.
/// The caller has already authenticated the registration and re-scanned the pin.
pub(crate) async fn preflight(
    root: &Path,
    profile: &Profile,
    input: &axiom_engine::checks::Selection<'_>,
) -> Result<(), Error> {
    use crate::git::{canonical, executable};
    use axiom_engine::checks::Stage;
    for (check, (selected, _)) in profile
        .checks
        .iter()
        .zip(profile.select(Stage::Preflight, input))
    {
        if !selected {
            continue;
        }
        let command = TestCommand::parse(&check.command)?;
        let cwd = if check.cwd == "." {
            root.to_owned()
        } else {
            root.join(&check.cwd)
        };
        if canonical(&cwd).await? != cwd
            || !tokio::fs::metadata(&cwd).await.is_ok_and(|m| m.is_dir())
        {
            return Err(Error::TestUnavailable);
        }
        let search = if command.program.contains(['/', '\\']) {
            &cwd
        } else {
            root
        };
        if executable(search, &command.program).await.is_none() {
            return Err(Error::TestUnavailable);
        }
    }
    Ok(())
}
