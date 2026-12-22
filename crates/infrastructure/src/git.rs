//! Local Git CLI worktrees. Never checkout, reset or clean the source repository.
use axiom_engine::feature::{Error, Location, Phase, Run, Worktrees};
#[cfg(unix)]
use nix::{errno::Errno, sys::signal::killpg, unistd::Pid};
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::{
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{fs, io::AsyncReadExt, process::Command, time::timeout};

pub struct Git;

impl Git {
    /// Use the same explicit executable search and child ownership as repository checks.
    pub async fn version(profile: &Path) -> Option<String> {
        let output = timeout(
            Duration::from_secs(5),
            isolated_git(profile, &["--version"]),
        )
        .await
        .ok()?
        .ok()?;
        git_version(&output)
    }
}

// Report only the numeric release, excluding vendor suffixes and any diagnostics.
fn git_version(output: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(output)
        .ok()?
        .trim_end()
        .strip_prefix("git version ")?;
    let mut parts = line.split(' ').next()?.split('.');
    let component = |value: &str| value.parse::<u16>().ok();
    Some(format!(
        "{}.{}.{}",
        component(parts.next()?)?,
        component(parts.next()?)?,
        component(parts.next()?)?
    ))
}

fn text(path: &Path) -> Result<&str, Error> {
    path.to_str().ok_or(Error::InvalidInput)
}

pub(super) async fn canonical(path: &Path) -> Result<PathBuf, Error> {
    let path = fs::canonicalize(path).await.map_err(|_| Error::Unowned)?;
    Ok(dunce::simplified(&path).to_owned())
}

pub(super) async fn exists(path: &Path) -> Result<bool, Error> {
    match fs::symlink_metadata(path).await {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Git),
    }
}

// A dropped Git future must also terminate helpers, including filters. On Unix,
// KillOnDrop handles the immediate child but does not signal its process group.
pub(super) struct OwnedChild(pub(super) Box<dyn ChildWrapper>);

impl OwnedChild {
    pub(super) fn spawn(command: Command) -> std::io::Result<Self> {
        let mut command = CommandWrap::from(command);
        command.wrap(KillOnDrop);
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());
        #[cfg(windows)]
        command
            .wrap(process_wrap::tokio::CreationFlags(0x08000000)) // CREATE_NO_WINDOW
            .wrap(process_wrap::tokio::JobObject);
        command.spawn().map(Self)
    }

    pub(super) async fn wait_for_check(&mut self) -> Result<ExitStatus, Error> {
        #[cfg(unix)]
        let group = self
            .0
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .ok_or(Error::Uncertain)?;
        let status = self.0.wait().await.map_err(|_| Error::Uncertain)?;
        #[cfg(unix)]
        group_exit(group).await?;
        Ok(status)
    }

    pub(super) async fn stop(&mut self) {
        if self.0.id().is_some() {
            let _ = self.stop_and_wait().await;
        }
    }

    /// A check retains its lease unless the group or job received the kill
    /// request and the wrapper confirmed exit. Keep reaping even on kill error.
    pub(super) async fn stop_and_wait(&mut self) -> Result<(), Error> {
        // A reaped leader's process group ID may already have been reused.
        // On Windows the job handle remains owned after its leader exits.
        #[cfg(unix)]
        if self.0.id().is_none() {
            return Err(Error::Uncertain);
        }
        let kill = self.0.start_kill();
        confirm_stop(kill, self.wait_for_check()).await
    }
}

/// waitpid does not own reparented helpers. Allow a short interval for
/// reaping after shutdown. Signal zero never kills a reused process group.
#[cfg(unix)]
async fn group_exit(group: i32) -> Result<(), Error> {
    wait_for_group_exit(|| killpg(Pid::from_raw(group), None)).await
}

#[cfg(unix)]
async fn wait_for_group_exit(mut probe: impl FnMut() -> nix::Result<()>) -> Result<(), Error> {
    for delay in [10, 25, 50, 100, 200] {
        match probe() {
            Err(Errno::ESRCH) => return Ok(()),
            // Darwin can return EPERM while a group contains only zombies.
            // A probe that finds no signalable member still needs to see ESRCH.
            Ok(()) | Err(Errno::EPERM) => tokio::time::sleep(Duration::from_millis(delay)).await,
            Err(_) => return Err(Error::Uncertain),
        }
    }
    if probe() == Err(Errno::ESRCH) {
        Ok(())
    } else {
        Err(Error::Uncertain)
    }
}

async fn confirm_stop(
    kill: std::io::Result<()>,
    wait: impl Future<Output = Result<ExitStatus, Error>>,
) -> Result<(), Error> {
    match (kill, timeout(Duration::from_secs(1), wait).await) {
        (Ok(()), Ok(Ok(_))) => Ok(()),
        _ => Err(Error::Uncertain),
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.0.id().is_some() {
            let _ = self.0.start_kill();
        }
    }
}

// Command resolution must not search a worker-controlled current directory.
// Explicit paths stay explicit. Retain the selected filename for multicall
// programs such as rustup, which rely on argv[0] even when reached by symlink.
pub(super) async fn executable(dir: &Path, program: &str) -> Option<PathBuf> {
    let dir = dir.to_owned();
    let name = PathBuf::from(program);
    tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        let name = match name.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("exe") => name,
            None => name.with_extension("exe"),
            _ => return None,
        };
        let explicit = name
            .parent()
            .is_some_and(|parent| !parent.as_os_str().is_empty());
        let available = |path: &Path| {
            let Ok(metadata) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            metadata.is_file()
        };
        if explicit {
            let path = dir.join(name);
            return (path.is_absolute() && available(&path)).then_some(path);
        }
        std::env::split_paths(&std::env::var_os("PATH")?)
            .filter(|root| root.is_absolute())
            .map(|root| root.join(&name))
            .find(|path| {
                available(path) && dunce::canonicalize(path).is_ok_and(|p| !p.starts_with(&dir))
            })
    })
    .await
    .ok()
    .flatten()
}

pub(super) fn local_command(dir: &Path, program: &Path) -> Command {
    let mut command = Command::new(program);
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
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1");
    command
}

pub(super) async fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    run_git(dir, args, Mode::Normal)
        .await
        .map(|(_, bytes)| bytes)
}

pub(super) async fn isolated_git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    run_git(dir, args, Mode::Isolated)
        .await
        .map(|(_, bytes)| bytes)
}

pub(super) enum Mode {
    Normal,
    Patch,
    Archive,
    Isolated,
    MergeTree,
    SymbolicRef,
    MergeCommit(u64),
}

pub(super) async fn run_git(
    dir: &Path,
    args: &[&str],
    mode: Mode,
) -> Result<(bool, Vec<u8>), Error> {
    let program = executable(dir, "git").await.ok_or(Error::Git)?;
    let mut command = local_command(dir, &program);
    if let Mode::MergeCommit(timestamp) = mode {
        for role in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{role}_NAME"), "Axiom")
                .env(format!("GIT_{role}_EMAIL"), "axiom@example.invalid")
                .env(format!("GIT_{role}_DATE"), format!("@{timestamp} +0000"));
        }
    }
    if matches!(mode, Mode::Patch) {
        // Binary-diff diagnostics are evidence, not localized display text.
        command.env("LC_ALL", "C");
    }
    if !matches!(mode, Mode::Normal | Mode::Patch) {
        // No URL rewriting, custom templates or global filters in a check copy.
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_ALLOW_PROTOCOL", "file")
            .args([
                "-c",
                "core.excludesFile=/dev/null",
                "-c",
                "core.attributesFile=/dev/null",
            ]);
    }
    #[cfg(unix)]
    command.args(["-c", "core.fileMode=true"]);
    command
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
        .stderr(Stdio::null());
    let mut child = OwnedChild::spawn(command).map_err(|_| Error::Git)?;
    let stdout = child.0.stdout().take().ok_or(Error::Git)?;
    let result = timeout(Duration::from_secs(60), async {
        let (limit, overflow) = match mode {
            Mode::Patch => (1024 * 1024, Error::PatchTooLarge),
            Mode::Archive => (16 * 1024 * 1024, Error::ArchiveTooLarge),
            _ => (16 * 1024 * 1024, Error::Git),
        };
        let mut bytes = Vec::new();
        stdout
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| Error::Git)?;
        if bytes.len() as u64 > limit {
            return Err(overflow);
        }
        let code = child.0.wait().await.map_err(|_| Error::Git)?.code();
        match code {
            Some(0) => Ok((true, bytes)),
            Some(1) if matches!(mode, Mode::MergeTree | Mode::SymbolicRef) => Ok((false, bytes)),
            _ => Err(Error::Git),
        }
    })
    .await
    .unwrap_or(Err(Error::Uncertain));
    if result.is_err() {
        child.stop().await;
    }
    result
}

pub(super) async fn line(dir: &Path, args: &[&str]) -> Result<String, Error> {
    parse_line(git(dir, args).await?)
}

pub(super) fn parse_line(mut data: Vec<u8>) -> Result<String, Error> {
    if data.pop() != Some(b'\n') {
        return Err(Error::Git);
    }
    String::from_utf8(data).map_err(|_| Error::InvalidInput)
}

pub(super) async fn checkout(path: &Path) -> Result<(), Error> {
    let top = line(path, &["rev-parse", "--show-toplevel"]).await?;
    validate_top(path, &top).await
}

async fn validate_top(path: &Path, top: &str) -> Result<(), Error> {
    if canonical(Path::new(top)).await? != path || canonical(path).await? != path {
        return Err(Error::Unowned);
    }
    Ok(())
}

pub(super) async fn head(dir: &Path) -> Result<String, Error> {
    let sha = line(dir, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Git);
    }
    Ok(sha)
}

// Reject hidden index flags (assume-unchanged or sparse) and unresolved entries.
pub(super) async fn visible_index(dir: &Path) -> Result<(), Error> {
    let index = git(dir, &["ls-files", "-v", "-z"]).await?;
    if index
        .split(|&b| b == 0)
        .any(|entry| !entry.is_empty() && !entry.starts_with(b"H "))
    {
        return Err(Error::Dirty);
    }
    Ok(())
}

async fn registered(run: &Run) -> Result<bool, Error> {
    let list = git(&run.repository, &["worktree", "list", "--porcelain", "-z"]).await?;
    let list = std::str::from_utf8(&list).map_err(|_| Error::InvalidInput)?;
    Ok(list
        .split('\0')
        .filter_map(|s| s.strip_prefix("worktree "))
        .any(|path| Path::new(path) == run.path))
}

// Ask one Git process for both paths, without retaining facts across ownership checks.
async fn checkout_directory(path: &Path, option: &str) -> Result<PathBuf, Error> {
    let output = line(
        path,
        &[
            "rev-parse",
            "--show-toplevel",
            "--path-format=absolute",
            option,
        ],
    )
    .await?;
    if let Some((top, directory)) = output.split_once('\n')
        && !directory.contains('\n')
        && Path::new(directory).is_absolute()
    {
        validate_top(path, top).await?;
        return Ok(directory.into());
    }
    // Git emits raw LF-separated paths. A valid Unix path can itself contain LF.
    checkout(path).await?;
    line(path, &["rev-parse", "--path-format=absolute", option])
        .await
        .map(PathBuf::from)
}

// Keep the receipt in Git's per-worktree administrative directory. Recreating
// the same branch and path yields a new registration without this receipt.
async fn receipt(run: &Run) -> Result<PathBuf, Error> {
    let common = checkout_directory(&run.repository, "--git-common-dir").await?;
    let admin = checkout_directory(&run.path, "--absolute-git-dir").await?;
    let admin = canonical(&admin).await?;
    let worktrees = canonical(&common.join("worktrees")).await?;
    if admin.parent() != Some(&worktrees)
        || !registered(run).await?
        || line(&run.path, &["symbolic-ref", "HEAD"]).await? != format!("refs/heads/{}", run.branch)
    {
        return Err(Error::Unowned);
    }
    Ok(admin.join(format!("axiom-{}", run.id)))
}

/// Validate both paths independently of the revision selected by the caller.
/// A pinned task does not depend on the source checkout's current HEAD.
pub(super) async fn checkout_paths(
    repository: &Path,
    root: &Path,
) -> Result<(PathBuf, PathBuf), Error> {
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
    Ok((repository, root))
}

impl Worktrees for Git {
    async fn resolve(&self, repository: &Path, root: &Path) -> Result<Location, Error> {
        let (repository, root) = checkout_paths(repository, root).await?;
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
        // Git's ordinary remove permits ignored files.
        visible_index(&run.path).await?;
        if !git(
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
    async fn paired_paths_require_the_checkout_root_even_with_unusual_names() {
        let temp = tempfile::tempdir().unwrap();
        let root = canonical(temp.path()).await.unwrap();
        let mut names = vec!["Città di prova"];
        if cfg!(unix) {
            names.push("two\nlines");
        }
        for name in names {
            let repo = root.join(name);
            fs::create_dir(&repo).await.unwrap();
            let repo = canonical(&repo).await.unwrap();
            let nested = repo.join("nested");
            fs::create_dir(&nested).await.unwrap();
            git(&repo, &["init", "-b", "main"]).await.unwrap();
            for option in ["--git-common-dir", "--absolute-git-dir"] {
                let directory = checkout_directory(&repo, option).await.unwrap();
                assert_eq!(canonical(&directory).await.unwrap(), repo.join(".git"));
                assert_eq!(
                    checkout_directory(&nested, option).await,
                    Err(Error::Unowned)
                );
            }
        }
    }

    #[test]
    fn version_excludes_untrusted_diagnostics() {
        for line in [
            "git version 2.45.0.windows.1",
            "git version 2.45.0 (Apple Git-152)",
            "git version 2.45.0\n",
        ] {
            assert_eq!(git_version(line.as_bytes()).as_deref(), Some("2.45.0"));
        }
        for line in [
            "2.45.0",
            "git version 2.token.1",
            "git version 2.45.0\nprivate",
        ] {
            assert_eq!(git_version(line.as_bytes()), None);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn check_shutdown_needs_both_kill_and_exit_confirmation() {
        use std::future::{pending, ready};
        let exited = || ready(Ok(ExitStatus::default()));
        assert_eq!(confirm_stop(Ok(()), exited()).await, Ok(()));
        assert_eq!(
            confirm_stop(Err(std::io::Error::other("kill failed")), exited()).await,
            Err(Error::Uncertain)
        );
        assert_eq!(
            confirm_stop(Ok(()), ready(Err(Error::Uncertain))).await,
            Err(Error::Uncertain)
        );
        assert_eq!(confirm_stop(Ok(()), pending()).await, Err(Error::Uncertain));
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn shutdown_cannot_confirm_a_reaped_leader_with_a_remaining_group() {
        // Simulate an acknowledged kill and a reaped leader. The test's own
        // live group makes the signal-zero observation deterministic.
        let group = nix::unistd::getpgrp().as_raw();
        let reaped = async {
            group_exit(group).await?;
            Ok(ExitStatus::default())
        };
        assert_eq!(confirm_stop(Ok(()), reaped).await, Err(Error::Uncertain));
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn shutdown_requires_group_disappearance_after_permission_denial() {
        let mut probes = [Ok(()), Err(Errno::EPERM), Err(Errno::ESRCH)].into_iter();
        let disappearance =
            wait_for_group_exit(|| probes.next().expect("group already disappeared"));
        assert_eq!(disappearance.await, Ok(()));
        assert_eq!(
            wait_for_group_exit(|| Err(Errno::EPERM)).await,
            Err(Error::Uncertain)
        );
        assert_eq!(
            wait_for_group_exit(|| Err(Errno::EINVAL)).await,
            Err(Error::Uncertain)
        );
    }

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
