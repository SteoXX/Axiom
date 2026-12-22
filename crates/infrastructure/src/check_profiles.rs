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
    let scanned = std::mem::replace(&mut current.checks, profile.checks.clone());
    // An ignored installation directory or a tool can disappear without
    // changing a single tracked byte. Never overwrite this with saved readiness.
    for check in &mut current.checks {
        let command = TestCommand::parse(&check.command);
        if command.as_ref().is_ok_and(|cmd| matches!(cmd.program.as_str(),"npm"|"pnpm"|"yarn"|"bun"))
            && scanned.iter().any(|c| c.cwd == check.cwd && matches!(&c.availability,Availability::Missing(items) if items.iter().any(|item|item=="package dependencies"))) {
            check.availability=Availability::Missing(vec!["package dependencies".into()]);
        } else if let Some(fresh) = scanned.iter().find(|c| {
            c.cwd == check.cwd
                && TestCommand::parse(&c.command) == command
        }) && matches!(fresh.availability, Availability::Missing(_))
        {
            check.availability.clone_from(&fresh.availability);
        }
    }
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
    let fresh = inspect(root, profile).await?;
    if fresh
        .checks
        .iter()
        .any(|c| c.approved && c.compatible() && matches!(c.availability, Availability::Missing(_)))
    {
        return Err(Error::TestUnavailable);
    }
    Ok(())
}

pub(crate) async fn inspect(root: &Path, profile: &Profile) -> Result<Profile, Error> {
    let (root, profile) = (root.to_owned(), profile.clone());
    tokio::task::spawn_blocking(move || compare(&root, &profile, false))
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
    let fresh = inspect(root, profile).await?;
    if !definition.compatible()
        || fresh
            .lookup(key)
            .is_none_or(|c| matches!(c.availability, Availability::Missing(_)))
        || matches!(definition.availability, Availability::Missing(_))
    {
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
        resolve(root, Some(check), &command).await?;
    }
    Ok(())
}

/// A PATH entry below the checkout cannot supply an implicit command,
/// even if a nested working directory is selected.
pub(crate) async fn resolve(
    root: &Path,
    check: Option<&Definition>,
    command: &TestCommand,
) -> Result<(std::path::PathBuf, std::path::PathBuf), Error> {
    use crate::git::{canonical, executable};
    let cwd = match check {
        Some(d) if d.cwd != "." => {
            let path = root.join(&d.cwd);
            if canonical(&path).await? != path
                || !tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_dir())
            {
                return Err(Error::Unowned);
            }
            path
        }
        _ => root.to_owned(),
    };
    let search = if command.program.contains(['/', '\\']) {
        &cwd
    } else {
        root
    };
    let program = executable(search, &command.program)
        .await
        .ok_or(Error::TestUnavailable)?;
    Ok((cwd, program))
}
