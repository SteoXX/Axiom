#[cfg(target_os = "macos")]
use super::macos::Owned;
#[cfg(windows)]
use super::windows::Owned;
use super::{REQUIREMENTS, policy};
use crate::{ServiceFailure as Failure, T3, WorkerPaths, cli, discover};
use axiom_engine::provider::DiscoveryError;
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, Weak},
    time::{Duration, SystemTime},
};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

type Trust = fn(&Path, &Path) -> bool;

pub(crate) async fn policy_present() -> bool {
    tokio::task::spawn_blocking(|| policy::exact(Path::new(REQUIREMENTS)))
        .await
        .unwrap_or(false)
}

pub(crate) fn clean_environment(cmd: &mut Command) {
    // No API keys, endpoint overrides, alternate launch arguments, LAN,
    // service-manager state or user-injected Node options cross this boundary.
    cmd.env_clear();
    for name in [
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_CTYPE",
        "TMPDIR",
        "TMP",
        "TEMP",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "SystemRoot",
        "SystemDrive",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ComSpec",
        "CODEX_HOME",
    ] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
}

struct Runtime {
    t3: PathBuf,
    codex: PathBuf,
    home: PathBuf,
    directory: PathBuf,
    search: OsString,
    trust: Trust,
}

fn reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(unix)]
    meta.is_symlink()
}

fn regular(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && !reparse(&m))
}

impl Runtime {
    fn new(t3: PathBuf, directory: PathBuf, trust: Trust) -> Result<(Self, File), Failure> {
        let paths = WorkerPaths::effective()?;
        let codex = paths.codex_path().map_err(|_| Failure::Codex)?;
        // An environment override is temporary. Never persist one in T3
        // settings, even if the override happens to point at a valid binary.
        if env::var_os("AXIOM_CODEX_PATH").is_some() {
            return Err(Failure::Configuration);
        }
        let home = paths.home;
        if WorkerPaths::saved()?.is_none() || !regular(&home.join(".axiom-worker-home")) {
            return Err(Failure::InvalidHome);
        }
        let lock_path = home.join(".axiom-service.lock");
        let lock = match File::options()
            .create_new(true)
            .write(true)
            .open(&lock_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && regular(&lock_path) => {
                File::open(lock_path).map_err(|_| Failure::Permissions)?
            }
            _ => return Err(Failure::Permissions),
        };
        lock.try_lock().map_err(|_| Failure::Occupied)?;
        let path = env::var_os("PATH").unwrap_or_default();
        let search = env::join_paths(
            codex
                .parent()
                .into_iter()
                .map(Path::to_owned)
                .chain(env::split_paths(&path))
                .filter(|root| {
                    root.is_absolute() && !root.starts_with(&directory) && !root.starts_with(&home)
                }),
        )
        .map_err(|_| Failure::Codex)?;
        if !env::split_paths(&search)
            .next()
            .is_some_and(|p| Some(p.as_path()) == codex.parent())
        {
            return Err(Failure::Codex);
        }
        Ok((
            Self {
                t3,
                codex,
                home,
                directory,
                search,
                trust,
            },
            lock,
        ))
    }

    fn configure(&self, cmd: &mut Command) {
        clean_environment(cmd);
        cmd.current_dir(&self.directory)
            .env("PATH", &self.search)
            .env("T3CODE_HOME", &self.home)
            .env("T3CODE_CODEX_LAUNCH_ARGS", policy::FLAGS.join(" "))
            .env("T3CODE_LAN", "false")
            .env("T3CODE_TAILSCALE_SERVE", "false")
            .env("T3CODE_AUTO_BOOTSTRAP_PROJECT_FROM_CWD", "false")
            .env("DO_NOT_TRACK", "1")
            .env("NO_COLOR", "1");
    }

    async fn probe(&self, path: &Path, args: &[&str]) -> Result<String, Failure> {
        let mut cmd = Command::new(path);
        self.configure(&mut cmd);
        // Codex can request cloud requirements and refresh a saved login even
        // during a config read. Give these commands no account or user config.
        // Leave the actual T3 launch and local login-status check independent.
        let _scratch = if path == self.codex && args.starts_with(&["-c"]) {
            let home = self.home.clone();
            let scratch = tokio::task::spawn_blocking(move || tempfile::tempdir_in(home))
                .await
                .map_err(|_| Failure::Permissions)?
                .map_err(|_| Failure::Permissions)?;
            cmd.current_dir(scratch.path())
                .env("CODEX_HOME", scratch.path())
                .args(policy::ANONYMOUS);
            Some(scratch)
        } else {
            None
        };
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cli::spawn(cli::owned_command(cmd)).map_err(|e| e.cause())?;
        let stdout = child.0.stdout().take().ok_or(Failure::Policy)?;
        let stderr = child.0.stderr().take().ok_or(Failure::Policy)?;
        let (out, err, ()) = timeout(Duration::from_secs(15), async {
            tokio::try_join!(
                cli::read_pipe(stdout, cli::MAX_BYTES),
                cli::read_pipe(stderr, cli::MAX_BYTES),
                async {
                    if child.0.wait().await.is_ok_and(|s| s.success()) {
                        Ok(())
                    } else {
                        Err(DiscoveryError::Failed)
                    }
                }
            )
        })
        .await
        .map_err(|_| DiscoveryError::Timeout)??;
        // Only login status is emitted on stderr. Never log either stream.
        let bytes = if args == ["login", "status"] && out.is_empty() {
            err
        } else {
            out
        };
        String::from_utf8(bytes).map_err(|_| Failure::Policy)
    }

    async fn verify(&self, preparing: bool) -> Result<(), Failure> {
        let trust = self.trust;
        let home = self.home.clone();
        let directory = self.directory.clone();
        tokio::task::spawn_blocking(move || {
            if !trust(&directory, &home)
                || !policy::exact(Path::new(REQUIREMENTS))
                || !regular(&home.join(".axiom-worker-home")) {
                return Err(Failure::Policy);
            }
            // Native platforms cannot bind a linked login target read-only.
            let codex_home = env::var_os("CODEX_HOME").map(PathBuf::from)
                .or_else(|| env::home_dir().map(|p| p.join(".codex"))).ok_or(Failure::Login)?;
            let auth = codex_home.join("auth.json");
            #[cfg(windows)]
            if !matches!(codex_home.join("managed_config.toml").symlink_metadata(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                return Err(Failure::Policy);
            }
            if !codex_home.is_absolute()
                || (!matches!(auth.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                    && !regular(&auth)) {
                return Err(Failure::Login);
            }
            Ok(())
        }).await.map_err(|_| Failure::Policy)??;
        let t3_version = self.probe(&self.t3, &["--version"]).await?;
        if t3_version.trim().strip_prefix("t3 v") != Some(T3::VERSION) {
            return Err(Failure::Policy);
        }
        if self.probe(&self.codex, &["--version"]).await?.trim() != "codex-cli 0.178.0" {
            return Err(Failure::Codex);
        }
        if self
            .probe(&self.codex, &["login", "status"])
            .await
            .map_err(|_| Failure::Login)?
            .lines()
            .last()
            != Some("Logged in using ChatGPT")
        {
            return Err(Failure::Login);
        }
        // Only read CLI configuration. No account login, app-server connection,
        // MCP connection, model request or provider execution is issued here.
        let deny = self
            .probe(&self.codex, &[&policy::FLAGS[..], &policy::PROBE].concat())
            .await?;
        let features = self
            .probe(
                &self.codex,
                &[&policy::FLAGS[..], &["features", "list"]].concat(),
            )
            .await?;
        let requirements = self
            .probe(
                &self.codex,
                &[
                    &policy::FLAGS[..],
                    &["app-server", "--print-startup-config"],
                ]
                .concat(),
            )
            .await?;
        if !policy::mcp_denied(&deny)
            || !policy::features_off(&features)
            || !policy::requirements_match(&requirements)
        {
            return Err(Failure::Policy);
        }
        let home = self.home.clone();
        let expected = policy::settings(&self.codex).ok_or(Failure::Codex)?;
        tokio::task::spawn_blocking(move || check_settings(&home, &expected, preparing))
            .await
            .map_err(|_| Failure::Configuration)?
    }

    async fn endpoint(&self, report: &str, pid: u32) -> Result<policy::Endpoint, Failure> {
        let bytes = runtime_record(&self.home).await?.ok_or(Failure::Policy)?;
        policy::Endpoint::parse(&bytes, report, pid).ok_or(Failure::Policy)
    }

    async fn policy(&self) -> Result<String, Failure> {
        self.probe(&self.t3, &["policy", "show"]).await
    }
}

fn check_settings(home: &Path, expected: &[u8], preparing: bool) -> Result<(), Failure> {
    let data = home.join("userdata");
    match data.symlink_metadata() {
        Ok(m) if m.is_dir() && !reparse(&m) => (),
        _ => return Err(Failure::Configuration),
    }
    let settings = data.join("settings.json");
    if preparing
        && matches!(settings.symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        use std::io::Write;
        let mut options = File::options();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .create_new(true)
            .write(true)
            .open(&settings)
            .and_then(|mut file| file.write_all(expected).and_then(|_| file.sync_all()))
            .map_err(|_| Failure::Configuration)?;
    }
    if regular(&settings)
        && settings
            .metadata()
            .is_ok_and(|m| m.len() == expected.len() as u64)
        && fs::read(&settings).is_ok_and(|b| b == expected)
    {
        Ok(())
    } else {
        Err(Failure::Configuration)
    }
}

// One engine owns one home. A disk file alone never qualifies a native PID.
// A weak reference lets independent adapter calls check the original handle
// without keeping the service alive after engine shutdown.
static CURRENT: Mutex<Weak<Session>> = Mutex::new(Weak::new());

struct Session {
    runtime: Runtime,
    _lock: File,
    owned: Mutex<Option<Owned>>,
    policy: String,
    pid: u32,
    endpoint: policy::Endpoint,
    launched: SystemTime,
    slots: u16,
}

impl Session {
    async fn personal_subscription(&self) -> bool {
        const LIMIT: u64 = 8 * 1024 * 1024;
        let dir = self.runtime.home.join("caches");
        if !tokio::fs::symlink_metadata(&dir)
            .await
            .is_ok_and(|m| m.is_dir() && !reparse(&m))
        {
            return false;
        }
        let status = dir.join("codex.json");
        let Ok(meta) = tokio::fs::symlink_metadata(&status).await else {
            return false;
        };
        let Ok(written) = meta.modified() else {
            return false;
        };
        if !meta.is_file()
            || reparse(&meta)
            || meta.len() > LIMIT
            || written < self.launched
            || !written.elapsed().is_ok_and(|age| age <= policy::REPORT_TTL)
        {
            return false;
        }
        let account = env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|p| p.join(".codex")));
        let Some(account) = account else {
            return false;
        };
        let earliest = match tokio::fs::symlink_metadata(account.join("auth.json")).await {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.launched,
            Ok(m) if m.is_file() && !reparse(&m) => match m.modified() {
                Ok(changed) if changed <= written => self.launched.max(changed),
                _ => return false,
            },
            _ => return false,
        };
        // Never retain account, project, message or model metadata.
        let Ok(file) = tokio::fs::File::open(status).await else {
            return false;
        };
        cli::read_pipe(file, LIMIT).await.is_ok_and(|bytes| {
            policy::personal_subscription(&bytes, &self.endpoint, earliest, SystemTime::now())
        })
    }

    async fn endpoint_matches(&self) -> bool {
        self.runtime
            .endpoint(&self.policy, self.pid)
            .await
            .is_ok_and(|e| e == self.endpoint)
    }

    fn running(&self) -> bool {
        self.owned
            .lock()
            .is_ok_and(|mut c| c.as_mut().is_some_and(Owned::running))
    }
}

pub struct WorkerService(Arc<Session>);

impl WorkerService {
    pub async fn start(directory: &Path, trust: Trust) -> Result<Self, Failure> {
        let t3 = cli::locate().await?;
        if !T3::can_start_service(&discover(&t3).await?) {
            return Err(Failure::Occupied);
        }
        let dir = directory.to_owned();
        let (runtime, lock) = tokio::task::spawn_blocking(move || Runtime::new(t3, dir, trust))
            .await
            .map_err(|_| Failure::Configuration)??;
        let slots = match env::var_os("AXIOM_T3_WORKER_SLOTS") {
            None => 5,
            Some(s) => s
                .to_str()
                .and_then(|v| v.parse::<u16>().ok())
                .filter(|n| *n > 0)
                .ok_or(Failure::Configuration)?,
        };
        if !policy::offline(&runtime.policy().await?) {
            return Err(Failure::Occupied);
        }
        runtime.verify(true).await?;
        let mut cmd = Owned::command(&runtime.t3);
        runtime.configure(&mut cmd);
        let launched = SystemTime::now();
        let mut owned = Owned::spawn(cmd).await?;
        let ready = timeout(Duration::from_secs(45), async {
            while owned.running() {
                let report = runtime.policy().await?;
                if policy::matches_server(&report, owned.pid()) {
                    runtime.verify(false).await?;
                    let endpoint = runtime.endpoint(&report, owned.pid()).await?;
                    if owned.running() {
                        return Ok((report, endpoint));
                    }
                    break;
                }
                if !policy::offline(&report) {
                    return Err(Failure::Policy);
                }
                sleep(Duration::from_millis(250)).await;
            }
            Err(Failure::Cli(DiscoveryError::Failed))
        })
        .await
        .unwrap_or(Err(DiscoveryError::Timeout.into()));
        let (policy, endpoint) = match ready {
            Ok(text) => text,
            Err(error) => {
                owned.stop().await?;
                return Err(error);
            }
        };
        let session = Arc::new(Session {
            runtime,
            _lock: lock,
            endpoint,
            launched,
            pid: owned.pid(),
            owned: Mutex::new(Some(owned)),
            policy,
            slots,
        });
        *CURRENT.lock().map_err(|_| Failure::Busy)? = Arc::downgrade(&session);
        Ok(Self(session))
    }

    pub fn running(&mut self) -> bool {
        self.0.running()
    }

    pub async fn stop(self) -> Result<(), Failure> {
        let owned = self
            .0
            .owned
            .lock()
            .map_err(|_| Failure::Busy)?
            .take()
            .ok_or(Failure::Stale)?;
        owned.stop().await
    }
}

fn current(t3: &Path) -> Result<Arc<Session>, DiscoveryError> {
    CURRENT
        .lock()
        .ok()
        .and_then(|s| s.upgrade())
        .filter(|s| {
            s.runtime.t3 == t3
                && s.running()
                && cli::config::home().as_deref() == Some(s.runtime.home.as_os_str())
        })
        .ok_or(DiscoveryError::Denied)
}

async fn recheck(t3: &Path, prior: Option<&str>) -> Result<u16, DiscoveryError> {
    let session = current(t3)?;
    if prior.is_some_and(|p| p.trim_end() != session.policy.trim_end()) {
        return Err(DiscoveryError::Denied);
    }
    session
        .runtime
        .verify(false)
        .await
        .map_err(|_| DiscoveryError::Denied)?;
    let policy = session
        .runtime
        .policy()
        .await
        .map_err(|_| DiscoveryError::Denied)?;
    if policy.trim_end() != session.policy.trim_end()
        || !session.personal_subscription().await
        || !session.endpoint_matches().await
        || !session.running()
    {
        return Err(DiscoveryError::Denied);
    }
    Ok(session.slots)
}

pub(crate) async fn attest(t3: &Path, policy: &str) -> Result<u16, DiscoveryError> {
    recheck(t3, Some(policy)).await
}

pub(crate) async fn before_effect(t3: &Path) -> Result<(), DiscoveryError> {
    recheck(t3, None).await.map(|_| ())
}

async fn runtime_record(home: &Path) -> Result<Option<Vec<u8>>, DiscoveryError> {
    let path = home.join("userdata/server-runtime.json");
    match tokio::fs::symlink_metadata(&path).await {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && !reparse(&m) && m.len() <= 4096 => (),
        _ => return Err(DiscoveryError::Denied),
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| DiscoveryError::Denied)?;
    cli::read_pipe(file, 4096).await.map(Some)
}

// Even for inspection without an ownership handle, do not allow T3 to
// present a local session token to a redirected origin.
pub(crate) async fn local_query(home: &Path, allow_missing: bool) -> Result<(), DiscoveryError> {
    match runtime_record(home).await? {
        None if allow_missing => Ok(()),
        Some(bytes) if policy::Endpoint::local(&bytes).is_some() => Ok(()),
        _ => Err(DiscoveryError::Denied),
    }
}

// An existing engine-owned service must still have its original endpoint
// before even a discovery query can present T3's short-lived CLI token.
pub(crate) async fn check_query(t3: &Path) -> Result<(), DiscoveryError> {
    let owner = CURRENT
        .lock()
        .map_err(|_| DiscoveryError::Denied)?
        .upgrade();
    if let Some(owner) = owner
        && owner.running()
    {
        return (owner.runtime.t3 == t3 && owner.endpoint_matches().await)
            .then_some(())
            .ok_or(DiscoveryError::Denied);
    }
    let home = cli::config::home().ok_or(DiscoveryError::Denied)?;
    local_query(Path::new(&home), true).await
}
