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
            let fd = fs::openat(&self.fd, name, FLAGS | OFlags::DIRECTORY, Mode::empty())?;
            self.check_device(&fd)?;
            Ok(Self {
                fd,
                root_stat: self.root_stat,
            })
        }

        pub fn file(&self, name: &Path) -> io::Result<File> {
            if self.kind(name)? != super::Kind::File {
                return Err(io::Error::other("not a regular file"));
            }
            let fd = fs::openat(&self.fd, name, FLAGS, Mode::empty())?;
            self.check_device(&fd)?;
            let file = File::from(fd);
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("not a regular file"));
            }
            Ok(file)
        }

        fn check_device(&self, fd: &std::os::fd::OwnedFd) -> io::Result<()> {
            if fs::fstat(fd)?.st_dev != self.root_stat.st_dev {
                return Err(io::Error::other("repository boundary"));
            }
            Ok(())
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

    pub struct Directory(PathBuf);

    impl Directory {
        pub fn open(path: &Path) -> io::Result<Self> {
            let metadata = fs::symlink_metadata(path)?;
            if !metadata.is_dir()
                || metadata.file_attributes() & REPARSE_POINT != 0
                || dunce::canonicalize(path)? != path
            {
                return Err(io::Error::other("repository boundary"));
            }
            Ok(Self(path.into()))
        }

        pub fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<PathBuf>>> {
            Self::open(&self.0)?;
            Ok(fs::read_dir(&self.0)?.map(|e| Ok(PathBuf::from(e?.file_name()))))
        }

        pub fn kind(&self, name: &Path) -> io::Result<super::Kind> {
            Self::open(&self.0)?;
            let metadata = fs::symlink_metadata(self.0.join(name))?;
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
            Self::open(&self.0.join(name))
        }

        pub fn file(&self, name: &Path) -> io::Result<File> {
            if self.kind(name)? != super::Kind::File {
                return Err(io::Error::other("not a regular file"));
            }
            let path = self.0.join(name);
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
    let mut directory = Directory::open(root)?;
    let mut parts = Path::new(path).components().peekable();
    while let Some(std::path::Component::Normal(part)) = parts.next() {
        let part = Path::new(part);
        if parts.peek().is_none() {
            return directory.file(part);
        }
        directory = directory.directory(part)?;
        // Do not open files inside a nested checkout or submodule.
        if directory.kind(Path::new(".git")).is_ok() {
            return Err(io::Error::other("repository boundary"));
        }
    }
    Err(io::Error::other("invalid repository path"))
}
