use super::{Error, Path, PathBuf, fs, key};
use nix::unistd::{Uid, setsid};
use std::{
    io,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        process::CommandExt,
    },
    process::Command,
};
use tokio::net::{UnixListener, UnixStream};

pub(super) fn check_directory(path: &Path, forbidden: u32) -> Result<(), Error> {
    let meta = fs::symlink_metadata(path).map_err(|_| Error::Storage)?;
    if !meta.is_dir() || meta.uid() != Uid::effective().as_raw() || meta.mode() & forbidden != 0 {
        return Err(Error::Unauthorized);
    }
    Ok(())
}

// Keep the path below sockaddr_un.sun_path on macOS even for long profiles.
fn address(profile: &Path) -> PathBuf {
    PathBuf::from(format!("/tmp/axiom-{}", Uid::effective())).join(key(profile))
}

fn authenticate(peer: UnixStream) -> Result<UnixStream, Error> {
    if peer
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == Uid::effective().as_raw())
    {
        Ok(peer)
    } else {
        Err(Error::Unauthorized)
    }
}

pub(crate) async fn connect(profile: &Path) -> Result<UnixStream, Error> {
    let stream = UnixStream::connect(address(profile))
        .await
        .map_err(|_| Error::Unavailable)?;
    authenticate(stream)
}

pub(crate) struct Listener {
    socket: UnixListener,
    path: PathBuf,
    inode: u64,
}

impl Listener {
    // Caller holds the singleton lock. Never unlink another user's socket,
    // a symlink, or an unexpected file left at this path.
    pub(crate) fn bind(profile: &Path) -> Result<Self, Error> {
        let path = address(profile);
        let dir = path.parent().ok_or(Error::Storage)?;
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(dir)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(Error::Storage);
        }
        check_directory(dir, 0o077)?;
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if !meta.file_type().is_socket() || meta.uid() != Uid::effective().as_raw() {
                return Err(Error::Unauthorized);
            }
            fs::remove_file(&path).map_err(|_| Error::Storage)?;
        }
        let socket = UnixListener::bind(&path).map_err(|_| Error::Unavailable)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .map_err(|_| Error::Storage)?;
        let inode = fs::symlink_metadata(&path)
            .map_err(|_| Error::Storage)?
            .ino();
        Ok(Self {
            socket,
            path,
            inode,
        })
    }

    pub(crate) async fn accept(&mut self) -> Result<UnixStream, Error> {
        let (peer, _) = self.socket.accept().await.map_err(|_| Error::Unavailable)?;
        authenticate(peer)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|meta| meta.file_type().is_socket() && meta.ino() == self.inode)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn detach(command: &mut Command) {
    // SAFETY: setsid is async-signal-safe and the child has no other hooks.
    unsafe { command.pre_exec(|| setsid().map(|_| ()).map_err(io::Error::from)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn private_socket_and_ownership_safe_cleanup() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path();
        let path = address(profile);
        let listener = Listener::bind(profile).unwrap();
        assert_eq!(
            fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        fs::remove_file(&path).unwrap();
        fs::write(&path, "unowned").unwrap();
        drop(listener);
        assert!(matches!(Listener::bind(profile), Err(Error::Unauthorized)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "unowned");
        fs::remove_file(path).unwrap();
    }
}
