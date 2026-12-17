//! Candidate commits and explicit local checks in a single owned worktree.
use crate::git::{Git, OwnedChild, executable, git, head, line, local_command, visible_index};
use axiom_engine::{
    feature::{AgentStatus, Error, Phase, Run, Worktrees},
    implementation::{Candidate, CandidateOps, Evidence, TestCommand},
};
use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    time::{Instant, timeout},
};

fn marker(run: &Run) -> String {
    format!("Axiom feature {}", run.id)
}

async fn checked_head(run: &Run) -> Result<String, Error> {
    if run.cancelled
        || run.phase != Phase::Bound
        || !run
            .binding
            .as_ref()
            .is_some_and(|b| b.status == AgentStatus::Completed && run.project == Some(b.project))
    {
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

async fn changes(run: &Run, sha: String) -> Result<Candidate, Error> {
    let args = [
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--ignore-submodules=none",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        &run.base,
        &sha,
    ];
    let mut listing = args.to_vec();
    listing.extend(["--name-only", "-z", "--"]);
    let names = git(&run.path, &listing).await?;
    let files: Vec<_> = std::str::from_utf8(&names)
        .map_err(|_| Error::InvalidCandidate)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect();
    if files.is_empty() {
        return Err(Error::NoChanges);
    }
    let mut patch = args.to_vec();
    patch.push("--");
    let bytes = git(&run.path, &patch).await?;
    if bytes.is_empty() || bytes.len() > 1024 * 1024 {
        return Err(Error::InvalidCandidate);
    }
    let diff = String::from_utf8(bytes).map_err(|_| Error::InvalidCandidate)?;
    Ok(Candidate { sha, files, diff })
}

impl CandidateOps for Git {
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
        let candidate = self.inspect(run).await.map_err(|_| Error::Uncertain)?;
        if candidate.sha != sha {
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
        let candidate = changes(run, sha).await?;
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
        if checked_head(run).await? != candidate.sha {
            return Err(Error::InvalidCandidate);
        }
        Ok(candidate)
    }

    async fn test(&self, run: &Run, command: &TestCommand) -> Result<Evidence, Error> {
        let current = self.inspect(run).await?;
        if run
            .implementation
            .as_ref()
            .is_some_and(|task| task.candidate.as_ref() != Some(&current))
        {
            return Err(Error::InvalidCandidate);
        }
        let program = executable(&run.path, &command.program)
            .await
            .ok_or(Error::TestUnavailable)?;
        let mut process = local_command(&run.path, &program);
        process.args(&command.args).env_remove("CARGO_TARGET_DIR");
        let start = Instant::now();
        let mut child = OwnedChild::spawn(process).map_err(|_| Error::TestUnavailable)?;
        let stdout = child.0.stdout().take().ok_or(Error::TestUnavailable)?;
        let stderr = child.0.stderr().take().ok_or(Error::TestUnavailable)?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let result = timeout(Duration::from_secs(300), async {
            tokio::try_join!(capture(stdout, &mut out), capture(stderr, &mut err))?;
            child.0.wait().await
        })
        .await;
        let exit = match result {
            Ok(Ok(status)) => status.code(),
            other => {
                child.stop().await;
                if other.is_ok() {
                    return Err(Error::TestUnavailable);
                }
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
            exit,
            duration_ms,
            output,
        })
    }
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
