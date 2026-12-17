//! Local Git CLI worktrees. Never checkout, reset or clean the source repository.
use axiom_engine::feature::{Error, Location, Phase, Run, Worktrees};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{fs, process::Command, time::timeout};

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
        ])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(60), command.output())
        .await
        .map_err(|_| Error::Uncertain)?
        .map_err(|_| Error::Git)?;
    if !output.status.success() {
        return Err(Error::Git);
    }
    Ok(output.stdout)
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
