//! An engine hosts one profile for its entire life. Bind the child environment
//! before recovery or at first explicit configuration. Never mutate process env.
use super::{DiscoveryError, is_launcher};
use serde::{Deserialize, Serialize};
use std::{env, ffi::OsString, path::PathBuf, sync::OnceLock};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerPaths {
    pub home: PathBuf,
    pub t3: PathBuf,
    pub codex: PathBuf,
}

static SAVED: OnceLock<Result<WorkerPaths, DiscoveryError>> = OnceLock::new();
static DESKTOP: OnceLock<()> = OnceLock::new();

const CODEX_NAMES: &[&str] = if cfg!(windows) {
    &["codex.exe"]
} else {
    &["codex"]
};

fn codex_launcher(file: &std::path::Path) -> bool {
    file.is_absolute()
        && file
            .file_name()
            .is_some_and(|n| CODEX_NAMES.iter().any(|name| n == *name))
        && file.parent().is_some_and(|p| env::join_paths([p]).is_ok())
}

impl WorkerPaths {
    pub fn bind(saved: Option<Result<Self, DiscoveryError>>) -> Result<(), DiscoveryError> {
        DESKTOP.get_or_init(|| ());
        if let Some(paths) = saved {
            SAVED.set(paths).map_err(|_| DiscoveryError::Denied)?;
        }
        Ok(())
    }

    pub fn saved() -> Result<Option<Self>, DiscoveryError> {
        SAVED.get().cloned().transpose()
    }

    pub fn overrides() -> Self {
        let path = |key| PathBuf::from(env::var_os(key).unwrap_or_default());
        Self {
            home: path("T3CODE_HOME"),
            t3: path("AXIOM_T3_PATH"),
            codex: path("AXIOM_CODEX_PATH"),
        }
    }

    pub fn effective() -> Result<Self, DiscoveryError> {
        let mut paths = Self::saved()?.unwrap_or_default();
        let overrides = Self::overrides();
        if env::var_os("T3CODE_HOME").is_some() {
            if !overrides.home.is_absolute()
                || (paths.home.is_absolute() && paths.home != overrides.home)
            {
                return Err(DiscoveryError::InvalidPath);
            }
            paths.home = overrides.home;
        }
        if env::var_os("AXIOM_T3_PATH").is_some() {
            if !overrides.t3.is_absolute() {
                return Err(DiscoveryError::InvalidPath);
            }
            paths.t3 = overrides.t3;
        }
        if env::var_os("AXIOM_CODEX_PATH").is_some() {
            paths.codex = overrides.codex;
        }
        Ok(paths)
    }

    // Loading an existing profile validates the stored selection, not the
    // installation it once pointed at. Discovery checks the effective paths.
    pub fn validate_tool_paths(&self) -> Result<(), DiscoveryError> {
        for file in [&self.t3, &self.codex] {
            if !file.as_os_str().is_empty()
                && (!file.is_absolute()
                    || file.file_name().is_none()
                    || file.as_os_str().as_encoded_bytes().contains(&0))
            {
                return Err(DiscoveryError::InvalidPath);
            }
        }
        if !self.codex.as_os_str().is_empty() && !codex_launcher(&self.codex) {
            return Err(DiscoveryError::InvalidPath);
        }
        Ok(())
    }

    pub fn validate_tools(&self) -> Result<(), DiscoveryError> {
        self.validate_tool_paths()?;
        for file in [&self.t3, &self.codex] {
            if !file.as_os_str().is_empty() && !is_launcher(file) {
                return Err(DiscoveryError::InvalidPath);
            }
        }
        Ok(())
    }

    // T3 resolves the command named codex. Keep the symlink name of npm
    // launchers and pin the same directory in the supervisor's PATH.
    pub fn codex_path(&self) -> Result<PathBuf, DiscoveryError> {
        if env::var_os("AXIOM_CODEX_PATH").is_some() || !self.codex.as_os_str().is_empty() {
            if codex_launcher(&self.codex) && is_launcher(&self.codex) {
                return Ok(self.codex.clone());
            }
            return Err(DiscoveryError::InvalidPath);
        }
        env::var_os("PATH")
            .as_deref()
            .into_iter()
            .flat_map(env::split_paths)
            .chain(env::home_dir().map(|dir| dir.join(".local/bin")))
            .filter(|dir| dir.is_absolute())
            .flat_map(|dir| CODEX_NAMES.iter().map(move |name| dir.join(name)))
            .find(|path| is_launcher(path))
            .ok_or(DiscoveryError::Missing)
    }
}

pub(crate) fn home() -> Option<OsString> {
    WorkerPaths::effective()
        .ok()
        .map(|p| p.home.into_os_string())
        .filter(|p| !p.is_empty())
}

pub(crate) fn unconfigured() -> bool {
    DESKTOP.get().is_some() && home().is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServiceFailure {
    Cli(DiscoveryError),
    InvalidHome,
    Occupied,
    Permissions,
    Configuration,
    Codex,
    Login,
    Isolation,
    Policy,
    Busy,
    Pending,
    Stale,
}

impl From<DiscoveryError> for ServiceFailure {
    fn from(value: DiscoveryError) -> Self {
        Self::Cli(value)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerTools {
    pub codex: Option<String>,
    pub python: Option<String>,
    pub overlay: bool,
    /// Linux must leave the global file absent. Native workers on the
    /// other hosts require an exact administrator-supplied file.
    pub system_policy: bool,
}

impl WorkerTools {
    pub async fn inspect() -> Self {
        use super::{Reply, execute};
        use std::path::Path;
        async fn version(path: &Path, prefix: &str) -> Option<String> {
            let Reply::Success(text) = execute(path, &["--version"], None).await.ok()? else {
                return None;
            };
            let v = text.trim().strip_prefix(prefix)?;
            semver::Version::parse(v)
                .ok()
                .filter(|v| v.pre.is_empty() && v.build.is_empty())
                .map(|v| v.to_string())
        }
        let codex = async {
            let path = tokio::task::spawn_blocking(|| WorkerPaths::effective()?.codex_path())
                .await
                .ok()?
                .ok()?;
            version(&path, "codex-cli ").await
        };
        #[cfg(not(target_os = "linux"))]
        return Self {
            codex: codex.await,
            system_policy: super::native::policy_present().await,
            ..Self::default()
        };
        #[cfg(target_os = "linux")]
        {
            let python = version(Path::new("/usr/bin/python3"), "Python ");
            let overlay = async {
                matches!(execute(Path::new("/usr/bin/bwrap"), &["--help"], None).await, Ok(Reply::Success(help)) if help.split_whitespace().any(|f| f=="--tmp-overlay"))
            };
            let (codex, python, overlay) = tokio::join!(codex, python, overlay);
            Self {
                codex,
                python,
                overlay,
                system_policy: !matches!(tokio::fs::symlink_metadata("/etc/codex").await,Err(e) if e.kind()==std::io::ErrorKind::NotFound),
            }
        }
    }

    pub fn problem(&self) -> Option<ServiceFailure> {
        #[cfg(target_os = "linux")]
        let policy_blocked = self.system_policy;
        #[cfg(not(target_os = "linux"))]
        let policy_blocked = !self.system_policy;
        if self.codex.as_deref() != Some("0.178.0") {
            Some(ServiceFailure::Codex)
        } else if policy_blocked {
            Some(ServiceFailure::Policy)
        } else if cfg!(target_os = "linux")
            && (!self.overlay
                || !self
                    .python
                    .as_ref()
                    .and_then(|s| semver::Version::parse(s).ok())
                    .is_some_and(|v| v.major == 3 && v.minor >= 10))
        {
            Some(ServiceFailure::Isolation)
        } else {
            None
        }
    }
}
