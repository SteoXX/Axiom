//! The engine profile lock serializes setup writers. Never replace settings or
//! adopt an existing T3 home on first save, even after an uncertain result.
use super::{ServiceFailure as Failure, WorkerPaths};
use nix::unistd::Uid;
use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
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

fn private(meta: &fs::Metadata) -> bool {
    meta.uid() == Uid::effective().as_raw() && meta.mode() & 0o077 == 0
}

fn location(profile: &Path, path: &Path) -> Result<(), Failure> {
    let parent = path.parent().ok_or(Failure::InvalidHome)?;
    if !path.is_absolute()
        || path.as_os_str().len() > 4095
        || path
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(|b| b.is_ascii_control())
        || parent.canonicalize().map_err(|_| Failure::InvalidHome)? != parent
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(Failure::InvalidHome);
    }
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor.join(".git")) {
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return Err(Failure::InvalidHome),
        }
    }
    let user = env::home_dir().ok_or(Failure::InvalidHome)?;
    for other in [
        profile.to_owned(),
        user.join(".t3"),
        user.join(".codex"),
        env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| user.join(".codex")),
    ] {
        let real = other.canonicalize().unwrap_or(other);
        if path.starts_with(&real) || real.starts_with(path) {
            return Err(Failure::InvalidHome);
        }
    }
    // A group-writable parent could redirect the launcher after validation.
    let m = parent.metadata().map_err(|_| Failure::Permissions)?;
    if !m.is_dir()
        || (m.uid() != Uid::effective().as_raw() && m.uid() != 0)
        || (m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0)
    {
        return Err(Failure::Permissions);
    }
    Ok(())
}

// Local registrations persist canonical roots even when Git metadata is
// temporarily missing. Recheck aliases in case a parent has since moved.
pub(super) fn outside_checkouts(
    catalog: &axiom_engine::catalog::Catalog,
    path: &Path,
) -> Result<(), Failure> {
    for repo in catalog.projects.iter().flat_map(|p| &p.repositories) {
        if let axiom_engine::catalog::Target::Local(root) = &repo.registration.target
            && (path.starts_with(root)
                || root.canonicalize().is_ok_and(|real| path.starts_with(real)))
        {
            return Err(Failure::InvalidHome);
        }
    }
    Ok(())
}

pub(super) fn check(profile: &Path, path: &Path, fresh: bool) -> Result<(), Failure> {
    location(profile, path)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Ok(m) if m.is_dir() && private(&m) && m.mode() & 0o700 == 0o700 => {}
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
        .is_ok_and(|m| m.is_file() && m.len() == MARKER.len() as u64)
        && fs::read(marker).is_ok_and(|b| b == MARKER);
    let earlier = match fs::symlink_metadata(&receipt) {
        Ok(m) if m.is_file() && m.len() <= 1024 => {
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
        || fs::symlink_metadata(path.join("userdata")).is_ok_and(|m| !m.is_dir())
    {
        return Err(Failure::Occupied);
    }
    const MIGRATION: &[u8] =
        include_bytes!("../../../providers/tests/fixtures/t3-worker-0.1.16.json");
    let settings = path.join("userdata/settings.json");
    match fs::symlink_metadata(&settings) {
        Ok(m)
            if earlier
                && m.is_file()
                && m.len() == MIGRATION.len() as u64
                && fs::read(&settings).is_ok_and(|b| b == MIGRATION) =>
        {
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        _ => Err(Failure::Configuration),
    }
}

pub(super) fn load(profile: &Path) -> Result<Option<WorkerPaths>, Failure> {
    let file = profile.join(FILE);
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(m) if private(&m) && m.is_file() && m.nlink() == 1 && m.len() <= MAX => (),
        _ => return Err(Failure::Configuration),
    }
    let mut body = Vec::new();
    File::options()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(file)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut body))
        .map_err(|_| Failure::Configuration)?;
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
    match fs::DirBuilder::new().mode(0o700).create(&paths.home) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => check(profile, &paths.home, true)?,
        Err(_) => return Err(Failure::Permissions),
        Ok(()) => (),
    }
    let mut marker = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(paths.home.join(".axiom-worker-home"))
        .map_err(|_| Failure::Occupied)?;
    marker
        .write_all(MARKER)
        .and_then(|_| marker.sync_all())
        .and_then(|_| File::open(&paths.home)?.sync_all())
        .map_err(|_| Failure::Permissions)?;
    let mut file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(profile.join(FILE))
        .map_err(|_| Failure::Configuration)?;
    file.write_all(&data)
        .and_then(|_| file.sync_all())
        .and_then(|_| File::open(profile)?.sync_all())
        .map_err(|_| Failure::Configuration)?;
    Ok(paths)
}
