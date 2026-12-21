pub(crate) mod config;
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) mod native;
#[cfg(target_os = "linux")]
pub(crate) mod service;

use super::{Probe, Reply};
use axiom_engine::provider::DiscoveryError;
use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

pub(super) const MAX_INPUT: usize = 8192;
// A reviewed plan includes the prior task graph and its saved decisions.
// Inspection also needs space for the echoed request, the proposal and JSON escaping.
pub(super) const MAX_REVIEW_INPUT: usize = 16 * 1024;

pub(super) enum Input<'a> {
    Standard(&'a str),
    Review(&'a str),
    Inspection(&'a str),
}

impl<'a> Input<'a> {
    fn bounded(self) -> Result<&'a str, DiscoveryError> {
        match self {
            Self::Standard(s) if s.len() <= MAX_INPUT => Ok(s),
            Self::Review(s) if s.len() <= MAX_REVIEW_INPUT => Ok(s),
            Self::Inspection(s) if s.len() <= axiom_engine::inspection::MAX_REVIEW_INPUT => Ok(s),
            _ => Err(DiscoveryError::InvalidOutput),
        }
    }
}

const MAX_BYTES: u64 = 64 * 1024;
const MAX_PLAN_REPORT: u64 = 512 * 1024;
// The host CLI prints every page of the project's thread list at once.
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;
const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Discover the local launcher only. No shell command strings or project paths.
pub struct T3;

pub(super) async fn locate() -> Result<PathBuf, DiscoveryError> {
    tokio::task::spawn_blocking(|| {
        let paths = config::WorkerPaths::effective()?;
        let launcher = resolve(
            (!paths.t3.as_os_str().is_empty()).then_some(paths.t3.as_os_str()),
            env::var_os("PATH").as_deref(),
            env::home_dir(),
        )?;
        #[cfg(windows)]
        if config::WorkerPaths::saved()?.is_some() {
            return native::windows::executable(launcher);
        }
        Ok(launcher)
    })
    .await
    .map_err(|_| DiscoveryError::Launch)?
}

fn is_launcher(path: &Path) -> bool {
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
}

fn resolve(
    explicit: Option<&OsStr>,
    path: Option<&OsStr>,
    home: Option<PathBuf>,
) -> Result<PathBuf, DiscoveryError> {
    if let Some(value) = explicit {
        let path = Path::new(value);
        return if path.is_absolute() && is_launcher(path) {
            Ok(path.to_owned())
        } else {
            Err(DiscoveryError::InvalidPath)
        };
    }

    // The official Windows installer writes t3.cmd. Prefer a native executable
    // in the same directory. Skip relative and empty PATH entries.
    let names: &[&str] = if cfg!(windows) {
        &["t3.exe", "t3.cmd"]
    } else {
        &["t3"]
    };
    path.into_iter()
        .flat_map(env::split_paths)
        .chain(home.map(|home| home.join(".local").join("bin")))
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_launcher(candidate))
        .ok_or(DiscoveryError::Missing)
}

async fn read_pipe(pipe: impl AsyncRead + Unpin, limit: u64) -> Result<Vec<u8>, DiscoveryError> {
    let mut bytes = Vec::new();
    pipe.take(limit + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| DiscoveryError::Failed)?;
    if bytes.len() as u64 > limit {
        return Err(DiscoveryError::InvalidOutput);
    }
    Ok(bytes)
}

// KillOnDrop covers the Windows job and the immediate child. On Unix,
// cancellation must also signal the entire group before dropping the handle.
struct ProbeChild(Box<dyn ChildWrapper>);

impl Drop for ProbeChild {
    fn drop(&mut self) {
        if self.0.id().is_some() {
            let _ = self.0.start_kill();
        }
    }
}

#[derive(Debug)]
pub(super) enum InvocationError {
    NotStarted(DiscoveryError),
    PossiblyStarted(DiscoveryError),
}

impl InvocationError {
    pub(super) fn cause(self) -> DiscoveryError {
        match self {
            Self::NotStarted(error) | Self::PossiblyStarted(error) => error,
        }
    }
}

fn spawn(mut command: CommandWrap) -> Result<ProbeChild, InvocationError> {
    use std::io::ErrorKind;
    // The wrapper can fail while attaching an already-created child to a job.
    // Tokio can also fail setting up async I/O inside spawn. Only attribute
    // definite launcher/path errors to the command before we get a child.
    let mut unsent = true;
    command
        .spawn_with(|native| {
            unsent = false;
            native.spawn().inspect_err(|error| {
                unsent = matches!(
                    error.kind(),
                    ErrorKind::NotFound
                        | ErrorKind::PermissionDenied
                        | ErrorKind::InvalidInput
                        | ErrorKind::NotADirectory
                        | ErrorKind::IsADirectory
                        | ErrorKind::InvalidFilename
                        | ErrorKind::ArgumentListTooLong
                        | ErrorKind::ExecutableFileBusy
                );
            })
        })
        .map(ProbeChild)
        .map_err(|error| {
            let cause = match error.kind() {
                ErrorKind::PermissionDenied => DiscoveryError::Denied,
                _ => DiscoveryError::Launch,
            };
            if unsent {
                InvocationError::NotStarted(cause)
            } else {
                InvocationError::PossiblyStarted(cause)
            }
        })
}

async fn initialized_home(home: &Path) -> bool {
    use tokio::fs::symlink_metadata;
    if !home.is_absolute() || !symlink_metadata(home).await.is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let data = home.join("userdata");
    if !symlink_metadata(&data).await.is_ok_and(|m| m.is_dir()) {
        return false;
    }
    // A nonempty directory alone conveys no ownership. Recognize an existing
    // T3 environment or a dedicated service receipt. Neither grants a start.
    if symlink_metadata(data.join("environment-id"))
        .await
        .is_ok_and(|m| m.is_file())
    {
        return true;
    }
    let receipt = home.join("axiom-worker-policy");
    symlink_metadata(&receipt)
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= 1024)
        && tokio::fs::read(receipt)
            .await
            .is_ok_and(|s| s.starts_with(b"axiom-single-worker-v2\n"))
}

impl Probe for PathBuf {
    fn fresh_readiness(&self) -> super::Readiness {
        if config::unconfigured() {
            super::Readiness::Unverified
        } else {
            super::Readiness::NotReady
        }
    }

    async fn fresh_home(&self) -> bool {
        let Some(home) = config::home() else {
            if config::unconfigured() {
                let Some(user) = env::home_dir() else {
                    return true;
                };
                return !initialized_home(&user.join(".t3")).await;
            }
            return false;
        };
        !initialized_home(Path::new(&home)).await
    }

    async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
        execute(self, args, None).await
    }
}

pub(super) async fn execute(
    path: &Path,
    args: &[&str],
    input: Option<Input<'_>>,
) -> Result<Reply, DiscoveryError> {
    let list = matches!(args, ["thread","list","--project",id,"--json"] if *id != super::NIL_PROJECT && !id.starts_with("./"));
    let limit = if list { MAX_LIST_BYTES } else { MAX_BYTES };
    execute_bounded(path, args, input, limit, 30)
        .await
        .map_err(InvocationError::cause)
}

pub(super) async fn execute_start(
    path: &Path,
    args: &[&str],
    input: Input<'_>,
    timeout_secs: u32,
) -> Result<Reply, InvocationError> {
    execute_bounded(path, args, Some(input), MAX_BYTES, timeout_secs).await
}

pub(super) async fn inspect_plan(path: &Path, thread: &str) -> Result<Reply, DiscoveryError> {
    execute_bounded(
        path,
        &["thread", "show", thread, "--messages", "100", "--json"],
        None,
        MAX_PLAN_REPORT,
        30,
    )
    .await
    .map_err(InvocationError::cause)
}

async fn execute_bounded(
    path: &Path,
    args: &[&str],
    input: Option<Input<'_>>,
    limit: u64,
    timeout_secs: u32,
) -> Result<Reply, InvocationError> {
    let input = input
        .map(Input::bounded)
        .transpose()
        .map_err(InvocationError::NotStarted)?;
    let dir = path
        .parent()
        .filter(|dir| dir.is_absolute())
        .ok_or(InvocationError::NotStarted(DiscoveryError::InvalidPath))?;
    // A default home is reserved for bounded reconciliation of a previously
    // initialized environment. A fresh home must not be initialized by a read.
    let mut command =
        if config::unconfigured() && args != ["--version"] && !args.ends_with(&["--help"]) {
            if !matches!(
                args,
                ["status", "--json"]
                    | ["environment", "list", "--json"]
                    | ["thread", "list", "--project", _, "--json"]
                    | ["thread", "show" | "configure", _, "--json"]
                    | ["thread", "show", _, "--messages", "100", "--json"]
            ) || input.is_some()
            {
                return Err(InvocationError::NotStarted(DiscoveryError::Denied));
            }
            let home = env::home_dir()
                .ok_or(InvocationError::NotStarted(DiscoveryError::InvalidPath))?
                .join(".t3");
            if !initialized_home(&home).await {
                return Err(InvocationError::NotStarted(DiscoveryError::Denied));
            }
            #[cfg(target_os = "linux")]
            let mut query = {
                let mut query = Command::new("/usr/bin/bwrap");
                query
                    .args([
                        "--die-with-parent",
                        "--ro-bind",
                        "/",
                        "/",
                        "--dev",
                        "/dev",
                        "--proc",
                        "/proc",
                        "--",
                    ])
                    .arg(path);
                query
            };
            #[cfg(not(target_os = "linux"))]
            let mut query = {
                if !tokio::fs::symlink_metadata(home.join("userdata/server-runtime.json"))
                    .await
                    .is_ok_and(|m| m.is_file() && m.len() <= 4096)
                {
                    return Err(InvocationError::NotStarted(DiscoveryError::Denied));
                }
                Command::new(path)
            };
            query.env("T3CODE_HOME", home);
            query
        } else {
            Command::new(path)
        };
    #[cfg(not(target_os = "linux"))]
    if config::WorkerPaths::saved().is_ok_and(|saved| saved.is_some()) {
        native::clean_environment(&mut command);
        if !args.ends_with(&["--help"]) {
            match args {
                ["thread", "start" | "send", ..] | ["project", "add", ..] => {
                    native::before_effect(path)
                        .await
                        .map_err(InvocationError::NotStarted)?
                }
                ["thread" | "project" | "environment" | "status", ..] => native::check_query(path)
                    .await
                    .map_err(InvocationError::NotStarted)?,
                _ => (),
            }
        }
    }
    if let Some(home) = config::home() {
        command.env("T3CODE_HOME", home);
    }
    command
        .args(args)
        .current_dir(dir)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env("NO_COLOR", "1")
        .env("DO_NOT_TRACK", "1");
    let child = spawn(owned_command(command))?;
    // The first invocation of the npm launcher can be substantially slower.
    let deadline = if input.is_some() {
        Duration::from_secs(u64::from(timeout_secs))
    } else if args == ["--version"] {
        VERSION_TIMEOUT
    } else {
        PROBE_TIMEOUT
    };
    collect(child, input, limit, deadline).await
}

fn owned_command(command: Command) -> CommandWrap {
    let mut command = CommandWrap::from(command);
    command.wrap(KillOnDrop);
    #[cfg(unix)]
    command.wrap(process_wrap::tokio::ProcessGroup::leader());
    #[cfg(windows)]
    command
        .wrap(process_wrap::tokio::CreationFlags(0x08000000)) // CREATE_NO_WINDOW
        .wrap(process_wrap::tokio::JobObject);
    command
}

async fn collect(
    mut child: ProbeChild,
    input: Option<&str>,
    limit: u64,
    deadline: Duration,
) -> Result<Reply, InvocationError> {
    let missing_pipe = || InvocationError::PossiblyStarted(DiscoveryError::Launch);
    let stdout = child.0.stdout().take().ok_or_else(missing_pipe)?;
    let stderr = child.0.stderr().take().ok_or_else(missing_pipe)?;
    let result = timeout(deadline, async {
        let stdin = child.0.stdin().take();
        let write = async move {
            if let Some(text) = input {
                stdin
                    .ok_or(DiscoveryError::Launch)?
                    .write_all(text.as_bytes())
                    .await
                    .map_err(|_| DiscoveryError::Failed)?;
            }
            Ok(())
        };
        let (output, error, ()) = tokio::try_join!(
            read_pipe(stdout, limit),
            read_pipe(stderr, MAX_BYTES),
            write
        )?;
        let status = child.0.wait().await.map_err(|_| DiscoveryError::Failed)?;
        if status.success() {
            Ok(Reply::Success(
                String::from_utf8(output).map_err(|_| DiscoveryError::InvalidOutput)?,
            ))
        } else if status.code() == Some(1) {
            Ok(Reply::Failure(String::from_utf8_lossy(&error).into_owned()))
        } else {
            Err(DiscoveryError::Failed)
        }
    })
    .await
    .unwrap_or(Err(DiscoveryError::Timeout));
    if result.is_err() && child.0.id().is_some() {
        let _ = child.0.start_kill();
        let _ = timeout(Duration::from_secs(1), child.0.wait()).await;
    }
    result.map_err(InvocationError::PossiblyStarted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn a_wrapper_failure_after_process_creation_never_proves_non_dispatch() {
        #[derive(Debug)]
        struct FailAfterSpawn;
        impl process_wrap::tokio::CommandWrapper for FailAfterSpawn {
            fn post_spawn(
                &mut self,
                _: &mut Command,
                _: &mut tokio::process::Child,
                _: &CommandWrap,
            ) -> std::io::Result<()> {
                Err(std::io::ErrorKind::NotFound.into())
            }
        }
        let mut native = Command::new(env::current_exe().unwrap());
        native.arg("--help").stdout(Stdio::null());
        let mut command = CommandWrap::from(native);
        command.wrap(KillOnDrop).wrap(FailAfterSpawn);
        assert!(matches!(
            spawn(command),
            Err(InvocationError::PossiblyStarted(DiscoveryError::Launch))
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_timeout_after_process_creation_is_uncertain() {
        let mut command = Command::new("sleep");
        command
            .arg("3")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = spawn(CommandWrap::from(command)).unwrap();
        assert!(matches!(
            collect(child, None, MAX_BYTES, Duration::from_millis(10)).await,
            Err(InvocationError::PossiblyStarted(DiscoveryError::Timeout))
        ));
    }

    #[tokio::test]
    async fn native_launcher_in_a_path_with_spaces_and_unicode() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("Città di prova");
        let bin = home.join(".local").join("bin");
        fs::create_dir_all(&bin).unwrap();
        let script = if cfg!(windows) { "t3.cmd" } else { "t3" };
        let cli = bin.join(script);
        let path = env::join_paths([Path::new("."), &bin]).unwrap();
        assert_eq!(
            resolve(None, Some(&path), None),
            Err(DiscoveryError::Missing)
        );
        #[cfg(windows)]
        fs::write(&cli, "@echo off\r\necho t3 v0.1.16\r\n").unwrap();
        // Keep the Unicode launcher path but never open the executable for
        // writing. A concurrent fork could inherit the writer until exec.
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/version.sh"),
            &cli,
        )
        .unwrap();
        assert_eq!(resolve(None, None, Some(home)).unwrap(), cli);
        assert_eq!(resolve(None, Some(&path), None).unwrap(), cli);
        assert_eq!(resolve(Some(cli.as_os_str()), None, None).unwrap(), cli);
        assert_eq!(
            resolve(Some(OsStr::new("relative")), Some(&path), None),
            Err(DiscoveryError::InvalidPath)
        );
        assert_eq!(
            resolve(Some(bin.join("missing").as_os_str()), Some(&path), None),
            Err(DiscoveryError::InvalidPath)
        );
        match cli.run(&["--version"]).await.expect("run version fixture") {
            Reply::Success(version) => assert_eq!(version.trim(), "t3 v0.1.16"),
            Reply::Failure(_) => panic!("version fixture returned a failure status"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_non_executable_file_cannot_shadow_the_next_launcher() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let other = root.path().join("bin");
        fs::create_dir(&other).unwrap();
        let first = root.path().join("t3");
        let second = other.join("t3");
        fs::write(&first, "").unwrap();
        fs::write(&second, "").unwrap();
        fs::set_permissions(&second, fs::Permissions::from_mode(0o700)).unwrap();
        let path = env::join_paths([root.path(), &other]).unwrap();
        assert_eq!(resolve(None, Some(&path), None).unwrap(), second);
        assert_eq!(
            resolve(Some(first.as_os_str()), Some(&path), None),
            Err(DiscoveryError::InvalidPath)
        );
    }

    fn python_launcher(dir: &Path, script: &str) -> PathBuf {
        fs::write(dir.join("probe.py"), script).unwrap();
        let cli = dir.join(if cfg!(windows) { "t3.cmd" } else { "t3" });
        #[cfg(windows)]
        fs::write(&cli, "@echo off\r\npython probe.py %*\r\n").unwrap();
        // Another concurrent fork can briefly inherit a writer to a newly
        // created executable. Execute a stable fixture instead (ETXTBSY).
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/probe.sh"),
            &cli,
        )
        .unwrap();
        cli
    }

    #[tokio::test]
    async fn cancelling_a_launcher_stops_its_sleeping_child() {
        let root = tempfile::tempdir().unwrap();
        let cli = python_launcher(
            root.path(),
            "import time; open('started','w').close(); time.sleep(1); open('leaked','w').close()",
        );
        let task = tokio::spawn(async move { cli.run(&["--version"]).await });
        timeout(Duration::from_secs(10), async {
            while !root.path().join("started").exists() {
                assert!(
                    !task.is_finished(),
                    "launcher exited before the child signalled readiness"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("launcher must start its child");
        task.abort();
        assert!(matches!(task.await, Err(error) if error.is_cancelled()));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!root.path().join("leaked").exists());
    }

    #[tokio::test]
    async fn reject_truncated_output() {
        let large = vec![b'x'; MAX_BYTES as usize + 1];
        assert_eq!(read_pipe(&large[..], MAX_LIST_BYTES).await.unwrap(), large);
        assert_eq!(read_pipe(&large[..], MAX_PLAN_REPORT).await.unwrap(), large);
        assert_eq!(
            read_pipe(&vec![0; MAX_PLAN_REPORT as usize + 1][..], MAX_PLAN_REPORT).await,
            Err(DiscoveryError::InvalidOutput)
        );
        assert_eq!(
            read_pipe(&large[..], MAX_BYTES).await,
            Err(DiscoveryError::InvalidOutput)
        );
    }

    #[tokio::test]
    async fn private_input_is_bounded_and_only_written_to_stdin() {
        let root = tempfile::tempdir().unwrap();
        let cli = python_launcher(
            root.path(),
            "import sys; assert sys.argv[1:] == ['-']; print(sys.stdin.buffer.read().hex())",
        );
        let reply = execute(&cli, &["-"], Some(Input::Standard("è\n!"))).await;
        assert!(matches!(reply,Ok(Reply::Success(text)) if text.trim()=="c3a80a21"));
        assert!(matches!(
            execute(&cli, &["-"], Some(Input::Standard(&"x".repeat(8193)))).await,
            Err(DiscoveryError::InvalidOutput)
        ));
    }

    #[test]
    fn only_review_context_can_exceed_the_standard_input_limit() {
        let text = "è".repeat(MAX_REVIEW_INPUT / 2);
        assert!(Input::Standard(&text).bounded().is_err());
        assert_eq!(Input::Review(&text).bounded().unwrap(), text);
        assert!(Input::Review(&(text + "x")).bounded().is_err());
        let largest = "è".repeat(axiom_engine::inspection::MAX_REVIEW_INPUT / 2);
        assert!(Input::Inspection(&largest).bounded().is_ok());
        assert!(Input::Inspection(&(largest + "x")).bounded().is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn permission_denied_is_distinct_from_a_missing_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-executable");
        fs::write(&path, "fixture").unwrap();
        assert!(matches!(
            execute(&path, &["--version"], None).await,
            Err(DiscoveryError::Denied)
        ));
    }
}
