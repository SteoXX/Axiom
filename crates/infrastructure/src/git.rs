//! Local Git CLI worktrees. Never checkout, reset or clean the source repository.
use axiom_engine::feature::{Error, Location, Phase, Run, Worktrees};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{fs, io::AsyncReadExt, process::Command, time::timeout};

pub struct Git;

fn text(path: &Path) -> Result<&str, Error> {
    path.to_str().ok_or(Error::InvalidInput)
}

async fn canonical(path: &Path) -> Result<PathBuf, Error> {
    let path = fs::canonicalize(path).await.map_err(|_| Error::Unowned)?;
    Ok(dunce::simplified(&path).to_owned())
}

async fn exists(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path).await {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Git),
    }
}

// A dropped Git future must also terminate helpers, including filters. On Unix,
// KillOnDrop handles the immediate child but does not signal its process group.
struct GitChild(Box<dyn ChildWrapper>);

impl Drop for GitChild {
    fn drop(&mut self) {
        if self.0.id().is_some() {
            let _ = self.0.start_kill();
        }
    }
}

async fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let mut command = Command::new("git");
    // In particular, never inherit an index or work tree from a calling hook.
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut command = CommandWrap::from(command);
    command.wrap(KillOnDrop);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    command
        .wrap(process_wrap::tokio::CreationFlags(0x08000000)) // CREATE_NO_WINDOW
        .wrap(process_wrap::tokio::JobObject);

    let mut child = GitChild(command.spawn().map_err(|_| Error::Git)?);
    let stdout = child.0.stdout().take().ok_or(Error::Git)?;
    let result = timeout(Duration::from_secs(60), async {
        const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
        let mut bytes = Vec::new();
        stdout
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| Error::Git)?;
        if bytes.len() as u64 > MAX_OUTPUT
            || !child.0.wait().await.map_err(|_| Error::Git)?.success()
        {
            return Err(Error::Git);
        }
        Ok(bytes)
    })
    .await
    .unwrap_or(Err(Error::Uncertain));
    if result.is_err() && child.0.id().is_some() {
        let _ = child.0.start_kill();
        let _ = timeout(Duration::from_secs(1), child.0.wait()).await;
    }
    result
}

async fn line(dir: &Path, args: &[&str]) -> Result<String, Error> {
    let mut data = git(dir, args).await?;
    if data.pop() != Some(b'\n') {
        return Err(Error::Git);
    }
    String::from_utf8(data).map_err(|_| Error::InvalidInput)
}

async fn checkout(path: &Path) -> Result<(), Error> {
    let top = line(path, &["rev-parse", "--show-toplevel"]).await?;
    if canonical(Path::new(&top)).await? != path || canonical(path).await? != path {
        return Err(Error::Unowned);
    }
    Ok(())
}

async fn head(dir: &Path) -> Result<String, Error> {
    let sha = line(dir, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Git);
    }
    Ok(sha)
}

async fn registered(run: &Run) -> Result<bool, Error> {
    let list = git(&run.repository, &["worktree", "list", "--porcelain", "-z"]).await?;
    let list = std::str::from_utf8(&list).map_err(|_| Error::InvalidInput)?;
    Ok(list
        .split('\0')
        .filter_map(|s| s.strip_prefix("worktree "))
        .any(|path| Path::new(path) == run.path))
}

// Keep the receipt in Git's per-worktree administrative directory. Recreating
// the same branch and path yields a new registration without this receipt.
async fn receipt(run: &Run) -> Result<PathBuf, Error> {
    checkout(&run.repository).await?;
    checkout(&run.path).await?;
    let common = line(
        &run.repository,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await?;
    let admin = line(&run.path, &["rev-parse", "--absolute-git-dir"]).await?;
    let admin = canonical(Path::new(&admin)).await?;
    let worktrees = canonical(&Path::new(&common).join("worktrees")).await?;
    if admin.parent() != Some(&worktrees)
        || !registered(run).await?
        || line(&run.path, &["symbolic-ref", "HEAD"]).await? != format!("refs/heads/{}", run.branch)
    {
        return Err(Error::Unowned);
    }
    Ok(admin.join(format!("axiom-{}", run.id)))
}

impl Worktrees for Git {
    async fn resolve(&self, repository: &Path, root: &Path) -> Result<Location, Error> {
        if !repository.is_absolute() || !root.is_absolute() {
            return Err(Error::InvalidInput);
        }
        let repository = canonical(repository).await?;
        let root = canonical(root).await?;
        text(&repository)?;
        text(&root)?;
        checkout(&repository).await?;
        if !fs::metadata(&root)
            .await
            .map_err(|_| Error::InvalidInput)?
            .is_dir()
        {
            return Err(Error::InvalidInput);
        }
        for parent in root.ancestors() {
            let metadata = parent.join(".git");
            if exists(&metadata).await? {
                // A placeholder directory, e.g. an empty ~/.git, is not a
                // checkout. Reject files, populated and unreadable directories.
                let mut entries = fs::read_dir(&metadata)
                    .await
                    .map_err(|_| Error::InvalidInput)?;
                if entries
                    .next_entry()
                    .await
                    .map_err(|_| Error::InvalidInput)?
                    .is_some()
                {
                    return Err(Error::InvalidInput);
                }
            }
        }
        let base = head(&repository).await?;
        Ok(Location {
            repository,
            root,
            base,
        })
    }

    async fn create(&self, run: &Run) -> Result<(), Error> {
        if exists(&run.path).await? || registered(run).await? {
            return Err(Error::Collision);
        }
        // -b refuses an existing ref. Pass the original commit, never a moving HEAD.
        git(
            &run.repository,
            &[
                "worktree",
                "add",
                "-b",
                &run.branch,
                "--",
                text(&run.path)?,
                &run.base,
            ],
        )
        .await?;
        if head(&run.path).await? != run.base {
            return Err(Error::Uncertain);
        }
        fs::create_dir(receipt(run).await?)
            .await
            .map_err(|_| Error::Uncertain)
    }

    async fn verify(&self, run: &Run) -> Result<(), Error> {
        let marker = fs::symlink_metadata(receipt(run).await?)
            .await
            .map_err(|_| Error::Unowned)?;
        if !marker.is_dir() {
            return Err(Error::Unowned);
        }
        if matches!(
            run.phase,
            Phase::Preparing | Phase::Prepared | Phase::Registering | Phase::Registered
        ) && head(&run.path).await? != run.base
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    async fn clean(&self, run: &Run) -> Result<(), Error> {
        self.verify(run).await?;
        // A Git lock belongs to the operator. Refuse before recording a
        // removal intent so a later explicit unlock permits normal cleanup.
        let admin = line(&run.path, &["rev-parse", "--absolute-git-dir"]).await?;
        if exists(&Path::new(&admin).join("locked")).await? {
            return Err(Error::Busy);
        }
        // Git's ordinary remove permits ignored files. Also refuse index flags
        // that could hide local edits from status (assume-unchanged or sparse).
        let index = git(&run.path, &["ls-files", "-v", "-z"]).await?;
        if index
            .split(|&b| b == 0)
            .any(|entry| !entry.is_empty() && !entry.starts_with(b"H "))
            || !git(
                &run.path,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--ignored",
                    "--untracked-files=all",
                    "--ignore-submodules=none",
                ],
            )
            .await?
            .is_empty()
        {
            return Err(Error::Dirty);
        }
        Ok(())
    }

    async fn remove(&self, run: &Run) -> Result<(), Error> {
        self.clean(run).await?;
        git(
            &run.repository,
            &["worktree", "remove", "--", text(&run.path)?],
        )
        .await?;
        Ok(())
    }

    async fn removed(&self, run: &Run) -> Result<bool, Error> {
        checkout(&run.repository).await?;
        Ok(!exists(&run.path).await? && !registered(run).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{advance, pause, resume, sleep};

    #[tokio::test]
    async fn cancellation_and_timeout_stop_git_helpers() {
        for cancel in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_owned();
            fs::write(root.join("helper.py"),
                "import time; open('started','w').close(); time.sleep(1); open('leaked','w').close()")
                .await.unwrap();
            let alias = if cfg!(windows) {
                "alias.probe=!python helper.py"
            } else {
                "alias.probe=!python3 helper.py"
            };
            let task = tokio::spawn(async move { git(&root, &["-c", alias, "probe"]).await });
            timeout(Duration::from_secs(10), async {
                while !dir.path().join("started").exists() {
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("Git helper must start");
            if cancel {
                task.abort();
                assert!(task.await.unwrap_err().is_cancelled());
            } else {
                pause();
                advance(Duration::from_secs(61)).await;
                resume();
                assert_eq!(task.await.unwrap(), Err(Error::Uncertain));
            }
            sleep(Duration::from_millis(1200)).await;
            assert!(!dir.path().join("leaked").exists());
        }
    }
}
