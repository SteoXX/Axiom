//! Scope the endpoint to the canonical profile, even through a path alias.
//! The kernel lock outlives every listener, request and owned worker.
use crate::Error;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;

pub(crate) async fn profile(path: &Path) -> Result<PathBuf, Error> {
    if !path.is_absolute() {
        return Err(Error::Storage);
    }
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(&path)
            .map_err(|_| Error::Storage)?;
        let path = path.canonicalize().map_err(|_| Error::Storage)?;
        #[cfg(unix)]
        unix::check_directory(&path, 0o022)?;
        Ok(path)
    })
    .await
    .map_err(|_| Error::Storage)?
}

fn key(profile: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(profile.as_os_str().as_encoded_bytes())
    )
}

pub(crate) fn lock(profile: &Path) -> Result<Option<File>, Error> {
    let mut options = File::options();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(nix::libc::O_NOFOLLOW);
    }
    let owner = options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join("engine.lock"))
        .map_err(|_| Error::Storage)?;
    match owner.try_lock() {
        Ok(()) => Ok(Some(owner)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(_) => Err(Error::Storage),
    }
}
