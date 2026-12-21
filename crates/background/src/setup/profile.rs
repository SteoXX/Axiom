//! The engine profile lock serializes setup writers. Never replace settings or
//! adopt an existing T3 home on first save, even after an uncertain result.
#[cfg(unix)]
use super::unix as platform;
#[cfg(windows)]
use super::windows as platform;
use super::{ServiceFailure as Failure, WorkerPaths};
use std::{
    env, fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

const FILE: &str = "worker-v1.json";
const MAX: u64 = 64 * 1024;
const MARKER: &[u8] = b"Axiom dedicated worker home v1\n";

pub(super) fn proposed(profile: &Path) -> PathBuf {
    let mut name = profile.as_os_str().to_owned();
    name.push("-workers");
    PathBuf::from(name)
}

// Local registrations persist canonical roots even when Git metadata is
// temporarily missing. Recheck aliases in case a parent has since moved.
pub(super) fn outside_checkouts(
    catalog: &axiom_engine::catalog::Catalog,
    path: &Path,
) -> Result<(), Failure> {
    for repo in catalog.projects.iter().flat_map(|p| &p.repositories) {
        if let axiom_engine::catalog::Target::Local(root) = &repo.registration.target
            && platform::inside(path, root)
        {
            return Err(Failure::InvalidHome);
        }
    }
    Ok(())
}

pub(super) fn check(profile: &Path, path: &Path, fresh: bool) -> Result<(), Failure> {
    let user = env::home_dir().ok_or(Failure::InvalidHome)?;
    let protected = [
        profile.to_owned(),
        user.join(".t3"),
        user.join(".codex"),
        env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| user.join(".codex")),
    ];
    platform::validate_location(profile, path, &protected)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Ok(m) if m.is_dir() && !platform::reparse(&m) => platform::check_dir(path)?,
        _ => return Err(Failure::Permissions),
    }
    let mut entries = fs::read_dir(path).map_err(|_| Failure::Permissions)?;
    if entries.next().is_none() {
        return Ok(());
    }
    if fresh {
        return Err(Failure::Occupied);
    }
    let marker = path.join(".axiom-worker-home");
    let receipt = path.join("axiom-worker-policy");
    let dedicated = fs::symlink_metadata(&marker)
        .is_ok_and(|m| m.is_file() && !platform::reparse(&m) && m.len() == MARKER.len() as u64)
        && if cfg!(target_os = "linux") {
            fs::read(marker).is_ok_and(|b| b == MARKER)
        } else {
            let mut receipt = Vec::new();
            platform::open_record(&marker)
                .and_then(|f| f.take(MARKER.len() as u64 + 1).read_to_end(&mut receipt))
                .is_ok()
                && receipt == MARKER
        };
    let earlier = match fs::symlink_metadata(&receipt) {
        Ok(m) if m.is_file() && !platform::reparse(&m) && m.len() <= 1024 => {
            if !cfg!(target_os = "linux") {
                return Err(Failure::Configuration);
            }
            let body = fs::read_to_string(&receipt).map_err(|_| Failure::Configuration)?;
            let valid = body
                .strip_prefix("axiom-single-worker-v2\n")
                .and_then(|b| b.split_once('\n'))
                .is_some_and(|(count, text)| {
                    count.parse::<u16>().is_ok_and(|n| n > 0)
                        && text.starts_with(
                            "No managed policy on this machine. Every setting belongs to the user.",
                        )
                        && text.contains("The running server (pid ")
                        && text.contains(", started ")
                        && text.ends_with(") runs without a policy, as installed.\n")
                });
            if !valid {
                return Err(Failure::Configuration);
            }
            true
        }
        Err(e) if e.kind() == ErrorKind::NotFound => false,
        _ => return Err(Failure::Configuration),
    };
    if !(dedicated || earlier)
        || fs::symlink_metadata(path.join("userdata"))
            .is_ok_and(|m| !m.is_dir() || platform::reparse(&m))
    {
        return Err(Failure::Occupied);
    }
    let settings = path.join("userdata/settings.json");
    match fs::symlink_metadata(&settings) {
        Ok(m) if m.is_file() && !platform::reparse(&m) && m.len() <= MAX => {
            let bytes = fs::read(&settings).map_err(|_| Failure::Configuration)?;
            #[cfg(target_os = "linux")]
            let valid = earlier
                && bytes
                    == include_bytes!("../../../providers/tests/fixtures/t3-worker-0.1.16.json");
            #[cfg(not(target_os = "linux"))]
            let valid = axiom_providers::native_settings(&bytes);
            valid.then_some(()).ok_or(Failure::Configuration)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        _ => Err(Failure::Configuration),
    }
}

pub(super) fn load(profile: &Path) -> Result<Option<WorkerPaths>, Failure> {
    let file = profile.join(FILE);
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && !platform::reparse(&m) && m.len() <= MAX => (),
        _ => return Err(Failure::Configuration),
    }
    let mut body = Vec::new();
    platform::open_record(&file)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut body))
        .map_err(|_| Failure::Configuration)?;
    if body.len() as u64 > MAX {
        return Err(Failure::Configuration);
    }
    let paths: WorkerPaths = serde_json::from_slice(&body).map_err(|_| Failure::Configuration)?;
    paths
        .validate_tool_paths()
        .map_err(|_| Failure::Configuration)?;
    check(profile, &paths.home, false)?;
    Ok(Some(paths))
}

pub(super) fn save(profile: &Path, mut paths: WorkerPaths) -> Result<WorkerPaths, Failure> {
    let overrides = WorkerPaths::overrides();
    if let Some(home) = env::var_os("T3CODE_HOME")
        && home != paths.home.as_os_str()
    {
        return Err(Failure::InvalidHome);
    }
    // A qualification wrapper is a temporary override, never a saved default.
    if env::var_os("AXIOM_T3_PATH").is_some() && paths.t3 == overrides.t3 {
        paths.t3.clear();
    }
    if env::var_os("AXIOM_CODEX_PATH").is_some() && paths.codex == overrides.codex {
        paths.codex.clear();
    }
    paths.validate_tools()?;
    let data = serde_json::to_vec(&paths).map_err(|_| Failure::Configuration)?;
    if data.len() as u64 > MAX || load(profile)?.is_some() {
        return Err(Failure::Configuration);
    }
    check(profile, &paths.home, true)?;
    match platform::create_dir(&paths.home) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => check(profile, &paths.home, true)?,
        Err(_) => return Err(Failure::Permissions),
        Ok(()) => (),
    }
    platform::check_dir(&paths.home)?;
    let mut marker = platform::create_file(&paths.home.join(".axiom-worker-home"))
        .map_err(|_| Failure::Occupied)?;
    marker
        .write_all(MARKER)
        .and_then(|_| marker.sync_all())
        .and_then(|_| platform::sync_dir(&paths.home))
        .map_err(|_| Failure::Permissions)?;
    let mut file =
        platform::create_file(&profile.join(FILE)).map_err(|_| Failure::Configuration)?;
    file.write_all(&data)
        .and_then(|_| file.sync_all())
        .and_then(|_| platform::sync_dir(profile))
        .map_err(|_| Failure::Configuration)?;
    Ok(paths)
}
