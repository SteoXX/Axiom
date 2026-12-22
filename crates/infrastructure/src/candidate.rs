//! Candidate commits and explicit local checks in a single owned worktree.
use crate::git::{
    Git, Mode, OwnedChild, canonical, checkout, executable, exists, git, head, isolated_git, line,
    local_command, run_git, visible_index,
};
use axiom_engine::{
    feature::{Error, Run, Worktrees},
    ids::RepositoryId,
    implementation::{Candidate, CandidateOps, CommitId, Evidence, TestCommand},
    parallel::{Resources, Suite},
};
use std::{path::Path, time::Duration};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt},
    time::{Instant, timeout},
};

fn marker(run: &Run) -> String {
    format!("Axiom feature {}", run.id)
}

async fn checked_head(run: &Run) -> Result<String, Error> {
    if !run.completed() {
        return Err(Error::InvalidCandidate);
    }
    Git.verify(run).await?;
    visible_index(&run.path).await?;
    head(&run.path).await
}

async fn at_base(run: &Run) -> Result<(), Error> {
    if checked_head(run).await? != run.base {
        return Err(Error::InvalidCandidate);
    }
    Ok(())
}

async fn configured_identity(dir: &Path) -> bool {
    for name in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
        if git(dir, &["-c", "user.useConfigOnly=true", "var", name])
            .await
            .is_err()
        {
            return false;
        }
    }
    true
}

/// Read only the two supplied commits, even when the checkout has local edits.
pub(crate) async fn changes(directory: &Path, base: &str, sha: String) -> Result<Candidate, Error> {
    let args = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--submodule=short",
        "--output-indicator-new=+",
        "--output-indicator-old=-",
        "--output-indicator-context= ",
        "--ignore-submodules=none",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        base,
        &sha,
    ];
    let mut listing = args.to_vec();
    listing.extend(["--name-only", "-z", "--"]);
    let (_, names) = run_git(directory, &listing, Mode::Patch).await?;
    let files: Vec<_> = std::str::from_utf8(&names)
        .map_err(|_| Error::UnsupportedPatch)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect();
    if files.is_empty() {
        return Err(Error::NoChanges);
    }
    let mut patch = args.to_vec();
    patch.push("--");
    let (_, bytes) = run_git(directory, &patch, Mode::Patch).await?;
    if bytes.is_empty() {
        return Err(Error::InvalidCandidate);
    }
    let diff = String::from_utf8(bytes).map_err(|_| Error::UnsupportedPatch)?;
    Ok(Candidate {
        sha: sha.try_into().map_err(|_| Error::InvalidCandidate)?,
        files,
        diff,
    })
}

pub(super) async fn prepare_copy(run: &Run, sha: &str) -> Result<(), Error> {
    let dir = run.check_path();
    fs::create_dir(&dir)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => Error::Collision,
            _ => Error::Git,
        })?;
    if canonical(&dir).await? != dir {
        return Err(Error::Unowned);
    }
    // The local fast path copies the entire object store, even with
    // --single-branch. Use file transport to copy just the reachable history.
    isolated_git(
        &dir,
        &[
            "clone",
            "--no-local",
            "--no-hardlinks",
            "--single-branch",
            "--branch",
            &run.branch,
            "--no-tags",
            "--no-recurse-submodules",
            "--template=",
            "--no-checkout",
            "--",
            run.repository.to_str().ok_or(Error::InvalidInput)?,
            ".",
        ],
    )
    .await?;
    if head(&dir).await? != sha {
        return Err(Error::InvalidCandidate);
    }
    isolated_git(&dir, &["remote", "remove", "origin"]).await?;
    isolated_git(
        &dir,
        &["checkout", "--detach", "--no-recurse-submodules", sha],
    )
    .await?;
    validate_copy(run, sha, true).await
}

pub(super) async fn validate_copy(run: &Run, sha: &str, pristine: bool) -> Result<(), Error> {
    let dir = run.check_path();
    let admin = dir.join(".git");
    if canonical(&dir).await? != dir
        || canonical(&admin).await? != admin
        || !fs::metadata(&admin)
            .await
            .map_err(|_| Error::Unowned)?
            .is_dir()
        || exists(&admin.join("objects/info/alternates")).await?
        || exists(&admin.join("info/exclude")).await?
        || isolated_git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await? != b"HEAD\n"
        || head(&dir).await? != sha
        || isolated_git(&dir, &["for-each-ref", "--format=%(objectname) %(refname)"]).await?
            != format!("{sha} refs/heads/{}\n", run.branch).as_bytes()
        || !isolated_git(&dir, &["remote"]).await?.is_empty()
    {
        return Err(Error::InvalidCandidate);
    }
    checkout(&dir).await?;
    visible_index(&dir).await?;
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ];
    if pristine {
        args.push("--ignored");
    }
    if !isolated_git(&dir, &args).await?.is_empty() {
        return Err(Error::Dirty);
    }
    Ok(())
}

impl CandidateOps for Git {
    async fn check_copy(&self, run: &Run, sha: &CommitId) -> Result<(), Error> {
        validate_copy(run, sha.as_str(), false).await
    }

    async fn commit(&self, run: &Run) -> Result<Candidate, Error> {
        at_base(run).await?;
        let dir = &run.path;
        git(dir, &["add", "--all", "--", "."]).await?;
        let tree = line(dir, &["write-tree"]).await?;
        if tree == line(dir, &["rev-parse", "--verify", "HEAD^{tree}"]).await? {
            return Err(Error::NoChanges);
        }
        let message = marker(run);
        let mut args = Vec::new();
        if !configured_identity(dir).await {
            args.extend([
                "-c",
                "user.name=Axiom",
                "-c",
                "user.email=axiom@example.invalid",
            ]);
        }
        args.extend([
            "commit-tree",
            "--no-gpg-sign",
            &tree,
            "-p",
            &run.base,
            "-m",
            &message,
        ]);
        let sha = line(dir, &args).await?;
        // Never advance an unexpected ref. Until this compare-and-swap succeeds
        // the object is unreachable and the worker edits remain in the checkout.
        at_base(run).await?;
        git(
            dir,
            &[
                "update-ref",
                "--no-deref",
                &format!("refs/heads/{}", run.branch),
                &sha,
                &run.base,
            ],
        )
        .await?;
        let candidate = self.inspect(run).await.map_err(|e| match e {
            // The owned commit exists. Its unrepresentable patch is a known
            // terminal failure, never an invitation to start another writer.
            Error::PatchTooLarge | Error::UnsupportedPatch => e,
            _ => Error::Uncertain,
        })?;
        if candidate.sha.as_str() != sha {
            return Err(Error::Uncertain);
        }
        Ok(candidate)
    }

    async fn inspect(&self, run: &Run) -> Result<Candidate, Error> {
        let sha = checked_head(run).await?;
        if sha == run.base {
            return Err(Error::NoChanges);
        }
        let raw = line(&run.path, &["cat-file", "commit", &sha]).await?;
        let (headers, message) = raw.split_once("\n\n").ok_or(Error::InvalidCandidate)?;
        let parents = headers
            .lines()
            .filter_map(|line| line.strip_prefix("parent "));
        if !parents.eq([run.base.as_str()]) || message != marker(run) {
            return Err(Error::InvalidCandidate);
        }
        let candidate = changes(&run.path, &run.base, sha).await?;
        // Ignored build products are expected. Never accept staged, tracked or
        // untracked differences, including dirty submodules and hidden index flags.
        if !git(
            &run.path,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
        )
        .await?
        .is_empty()
        {
            return Err(Error::Dirty);
        }
        if checked_head(run).await? != candidate.sha.as_str() {
            return Err(Error::InvalidCandidate);
        }
        Ok(candidate)
    }

    async fn test(&self, run: &Run, command: &TestCommand) -> Result<Evidence, Error> {
        test_writer(run, command, None).await
    }
}

pub(super) async fn test_writer(
    run: &Run,
    command: &TestCommand,
    context: Option<(&Suite, RepositoryId)>,
) -> Result<Evidence, Error> {
    let current = Git.inspect(run).await?;
    if run
        .implementation
        .as_ref()
        .is_some_and(|task| task.candidate.as_ref() != Some(&current))
    {
        return Err(Error::InvalidCandidate);
    }
    prepare_copy(run, current.sha.as_str()).await?;
    let resources = Resources::for_run(run, context.and_then(|(suite, _)| suite.resources.port));
    prepare_output(&resources).await?;
    let approval = if let Some((suite, id)) = context
        && let Some(profile) = &suite
            .pins
            .get(&id)
            .ok_or(Error::Stale)?
            .repository
            .registration
            .profile
    {
        let work = run.implementation.as_ref().ok_or(Error::Stale)?;
        Some((profile, work.request.command.as_str()))
    } else {
        None
    };
    check_command(run, &current.sha, command, &resources, context, approval).await
}

pub(super) async fn prepare_output(resources: &Resources) -> Result<(), Error> {
    for dir in [resources.output.clone(), resources.output.join("tmp")] {
        fs::create_dir(&dir).await.map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => Error::Collision,
            _ => Error::Git,
        })?;
        if canonical(&dir).await? != dir {
            return Err(Error::Unowned);
        }
    }
    Ok(())
}

pub(super) async fn check_command(
    run: &Run,
    sha: &CommitId,
    command: &TestCommand,
    resources: &Resources,
    context: Option<(&Suite, RepositoryId)>,
    approval: Option<(&axiom_engine::checks::Profile, &str)>,
) -> Result<Evidence, Error> {
    let directory = run.check_path();
    let definition = crate::check_profiles::invocation(
        &directory,
        command,
        approval,
        context.map(|(suite, _)| suite),
    )
    .await?;
    let cwd = match definition {
        Some(d) if d.cwd != "." => {
            let path = directory.join(&d.cwd);
            if canonical(&path).await? != path
                || !fs::metadata(&path).await.is_ok_and(|m| m.is_dir())
            {
                return Err(Error::Unowned);
            }
            path
        }
        _ => directory.clone(),
    };
    let search = if command.program.contains(['/', '\\']) {
        &cwd
    } else {
        &directory
    };
    let program = executable(search, &command.program)
        .await
        .ok_or(Error::TestUnavailable)?;
    let mut process = local_command(&cwd, &program);
    for arg in &command.args {
        if definition.is_some_and(|d| d.kind == axiom_engine::checks::Kind::NativeSmoke)
            && let Some(relative) = arg.strip_prefix("${CARGO_TARGET_DIR}/")
        {
            if !Path::new(relative)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err(Error::InvalidInput);
            }
            process.arg(resources.output.join("target").join(relative));
        } else {
            process.arg(arg);
        }
    }
    // A check only sees registrations and a fixed port granted for this task.
    for key in std::env::vars_os().map(|(key, _)| key) {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("AXIOM_REPO_")
        {
            process.env_remove(key);
        }
    }
    let tmp = resources.output.join("tmp");
    process
        .env_remove("AXIOM_TEST_PORT")
        .env("AXIOM_TEST_DB", resources.output.join("test.sqlite3"))
        .env("CARGO_TARGET_DIR", resources.output.join("target"))
        .env("TMPDIR", &tmp)
        .env("TEMP", &tmp)
        .env("TMP", &tmp);
    if let Some(port) = resources.port {
        process.env("AXIOM_TEST_PORT", port.to_string());
    }
    if let Some((suite, own)) = context {
        for (id, copy) in &suite.copies {
            let path = if *id == own { run } else { copy };
            process.env(
                format!("AXIOM_REPO_{}", id.to_string().replace('-', "_")),
                path.check_path(),
            );
        }
    }
    let start = Instant::now();
    let mut child = OwnedChild::spawn(process).map_err(|_| Error::TestUnavailable)?;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let result = timeout(
        Duration::from_secs(definition.map_or(300, |d| d.timeout_secs)),
        async {
            let stdout = child.0.stdout().take().ok_or(Error::TestUnavailable)?;
            let stderr = child.0.stderr().take().ok_or(Error::TestUnavailable)?;
            tokio::try_join!(capture(stdout, &mut out), capture(stderr, &mut err))
                .map_err(|_| Error::TestUnavailable)?;
            child.wait_for_check().await
        },
    )
    .await;
    let exit = match result {
        Ok(Ok(status)) => status.code(),
        Ok(Err(error)) => {
            child.stop_and_wait().await?;
            return Err(error);
        }
        Err(_) => {
            child.stop_and_wait().await?;
            None
        }
    };
    let duration_ms = start.elapsed().as_millis() as u64;
    let mut output = render(&out);
    if !err.is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&render(&err));
    }
    Ok(Evidence {
        checkout_changed: Git.check_copy(run, sha).await.is_err(),
        directory,
        exit,
        duration_ms,
        output,
    })
}

const CAPTURE: usize = 32 * 1024;

// Keep draining both pipes after the display budget to avoid deadlocking a
// verbose check or terminating it prematurely with a broken pipe.
async fn capture(mut pipe: impl AsyncRead + Unpin, bytes: &mut Vec<u8>) -> std::io::Result<()> {
    let mut chunk = [0; 8192];
    loop {
        let size = pipe.read(&mut chunk).await?;
        if size == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..size.min(CAPTURE + 1 - bytes.len())]);
    }
}

fn render(bytes: &[u8]) -> String {
    let mut text = String::from_utf8_lossy(&bytes[..bytes.len().min(CAPTURE)]).into_owned();
    if bytes.len() > CAPTURE {
        text.push_str("\n[…]\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn verbose_checks_drain_the_tail_and_mark_only_overflowing_output() {
        for size in [CAPTURE, CAPTURE * 12] {
            let input = vec![b'x'; size];
            let mut pipe = input.as_slice();
            let mut kept = Vec::new();
            capture(&mut pipe, &mut kept).await.unwrap();
            assert!(pipe.is_empty());
            assert_eq!(kept.len(), size.min(CAPTURE + 1));
            assert_eq!(render(&kept).ends_with("\n[…]\n"), size > CAPTURE);
        }
    }
}
