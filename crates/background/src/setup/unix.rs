use super::ServiceFailure as Failure;
use nix::unistd::Uid;
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

fn private(meta: &fs::Metadata) -> bool {
    meta.uid() == Uid::effective().as_raw() && meta.mode() & 0o077 == 0
}

pub(super) fn validate_location(
    _profile: &Path,
    path: &Path,
    protected: &[PathBuf],
) -> Result<(), Failure> {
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
    for other in protected {
        if inside(path, other) || inside(other, path) {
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

pub(super) fn inside(path: &Path, root: &Path) -> bool {
    if path.starts_with(root) || root.canonicalize().is_ok_and(|r| path.starts_with(r)) {
        return true;
    }
    // A case-insensitive APFS volume can expose the same directory through
    // different case and Unicode spellings, including non-ASCII names.
    #[cfg(target_os = "macos")]
    if let Ok(other) = root.metadata() {
        return path.ancestors().any(|a| {
            a.metadata()
                .is_ok_and(|m| m.dev() == other.dev() && m.ino() == other.ino())
        });
    }
    false
}

pub(super) fn check_dir(path: &Path) -> Result<(), Failure> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() && private(&m) && m.mode() & 0o700 == 0o700 => Ok(()),
        _ => Err(Failure::Permissions),
    }
}

pub(super) fn create_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

pub(super) fn create_file(path: &Path) -> io::Result<File> {
    File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
}

pub(super) fn open_record(path: &Path) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)?;
    let m = file.metadata()?;
    if !private(&m) || !m.is_file() || m.nlink() != 1 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

pub(super) fn reparse(meta: &fs::Metadata) -> bool {
    meta.is_symlink()
}
