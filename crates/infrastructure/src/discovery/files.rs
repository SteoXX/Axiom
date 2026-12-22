use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

#[cfg(unix)]
mod platform {
    use super::*;
    use rustix::fs::{self, Dir, FileType, Mode, OFlags};
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    const FLAGS: OFlags = OFlags::RDONLY
        .union(OFlags::CLOEXEC)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::NONBLOCK);

    pub struct Directory {
        fd: std::os::fd::OwnedFd,
        root_stat: fs::Stat,
    }

    impl Directory {
        pub fn open(path: &Path) -> io::Result<Self> {
            let fd = fs::open(path, FLAGS | OFlags::DIRECTORY, Mode::empty())?;
            let root_stat = fs::fstat(&fd)?;
            Ok(Self { fd, root_stat })
        }

        pub fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<PathBuf>>> {
            Ok(Dir::read_from(&self.fd)?.filter_map(|entry| match entry {
                Ok(entry) => {
                    let name = OsStr::from_bytes(entry.file_name().to_bytes());
                    (name != "." && name != "..").then(|| Ok(PathBuf::from(name)))
                }
                Err(error) => Some(Err(error.into())),
            }))
        }

        pub fn kind(&self, name: &Path) -> io::Result<super::Kind> {
            let stat = fs::statat(&self.fd, name, fs::AtFlags::SYMLINK_NOFOLLOW)?;
            Ok(match FileType::from_raw_mode(stat.st_mode) {
                FileType::RegularFile => super::Kind::File,
                FileType::Directory => super::Kind::Directory,
                _ => super::Kind::Other,
            })
        }

        pub fn directory(&self, name: &Path) -> io::Result<Self> {
            let fd = self.open_child(name, FLAGS | OFlags::DIRECTORY)?;
            Ok(Self {
                fd,
                root_stat: self.root_stat,
            })
        }

        pub fn file(&self, name: &Path) -> io::Result<File> {
            if self.kind(name)? != super::Kind::File {
                return Err(io::Error::other("not a regular file"));
            }
            let fd = self.open_child(name, FLAGS)?;
            let file = File::from(fd);
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("not a regular file"));
            }
            Ok(file)
        }

        fn open_child(&self, name: &Path, flags: OFlags) -> io::Result<std::os::fd::OwnedFd> {
            #[cfg(target_os = "linux")]
            match fs::openat2(
                &self.fd,
                name,
                flags,
                Mode::empty(),
                fs::ResolveFlags::BENEATH
                    | fs::ResolveFlags::NO_SYMLINKS
                    | fs::ResolveFlags::NO_XDEV,
            ) {
                Ok(fd) => return Ok(fd),
                Err(rustix::io::Errno::NOSYS) => {}
                Err(error) => return Err(error.into()),
            }
            let fd = fs::openat(&self.fd, name, flags, Mode::empty())?;
            if fs::fstat(&fd)?.st_dev != self.root_stat.st_dev {
                return Err(io::Error::other("repository boundary"));
            }
            Ok(fd)
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        fs::{self, OpenOptions},
        os::windows::fs::{MetadataExt, OpenOptionsExt},
    };

    const REPARSE_POINT: u32 = 0x400;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x3;

    pub struct Directory {
        path: PathBuf,
        // Keep the opened directory from being renamed or replaced while
        // inspecting its children. The handle is never used for writes.
        _handle: File,
    }

    impl Directory {
        pub fn open(path: &Path) -> io::Result<Self> {
            let handle = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ_WRITE)
                .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
                .open(path)?;
            let metadata = handle.metadata()?;
            if !metadata.is_dir()
                || metadata.file_attributes() & REPARSE_POINT != 0
                || dunce::canonicalize(path)? != path
            {
                return Err(io::Error::other("repository boundary"));
            }
            Ok(Self {
                path: path.into(),
                _handle: handle,
            })
        }

        pub fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<PathBuf>>> {
            Ok(fs::read_dir(&self.path)?.map(|e| Ok(PathBuf::from(e?.file_name()))))
        }

        pub fn kind(&self, name: &Path) -> io::Result<super::Kind> {
            let metadata = fs::symlink_metadata(self.path.join(name))?;
            Ok(if metadata.file_attributes() & REPARSE_POINT != 0 {
                super::Kind::Other
            } else if metadata.is_file() {
                super::Kind::File
            } else if metadata.is_dir() {
                super::Kind::Directory
            } else {
                super::Kind::Other
            })
        }

        pub fn directory(&self, name: &Path) -> io::Result<Self> {
            Self::open(&self.path.join(name))
        }

        pub fn file(&self, name: &Path) -> io::Result<File> {
            if self.kind(name)? != super::Kind::File {
                return Err(io::Error::other("not a regular file"));
            }
            let path = self.path.join(name);
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(OPEN_REPARSE_POINT)
                .open(&path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file()
                || metadata.file_attributes() & REPARSE_POINT != 0
                || dunce::canonicalize(&path)? != path
                || same_file::Handle::from_file(file.try_clone()?)?
                    != same_file::Handle::from_path(&path)?
            {
                return Err(io::Error::other("repository boundary"));
            }
            Ok(file)
        }
    }
}

pub use platform::Directory;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Other,
}

/// Resolve a known repository-relative script one component at a time.
pub fn file_at(root: &Path, path: &str) -> io::Result<File> {
    let parts = Path::new(path).components();
    if path.len() > super::MAX_PATH || parts.clone().count() > super::MAX_DEPTH + 1 {
        return Err(io::Error::other("verification input path limit"));
    }
    let root = Directory::open(root)?;
    let mut directories = vec![root];
    let mut parts = parts.peekable();
    while let Some(std::path::Component::Normal(part)) = parts.next() {
        let part = Path::new(part);
        let directory = directories
            .last()
            .ok_or_else(|| io::Error::other("repository boundary"))?;
        if parts.peek().is_none() {
            return directory.file(part);
        }
        if part.to_str().is_none_or(super::skip_directory) {
            return Err(io::Error::other("excluded directory"));
        }
        let directory = directory.directory(part)?;
        // Do not open files inside a nested checkout or submodule.
        if directory.kind(Path::new(".git")).is_ok() {
            return Err(io::Error::other("repository boundary"));
        }
        directories.push(directory);
    }
    Err(io::Error::other("invalid repository path"))
}
