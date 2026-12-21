//! Create with a protected DACL in the original syscall. Recheck the security
//! descriptor on the same handle used to read a saved profile.
use super::ServiceFailure as Failure;
use crate::transport::{current_user, sid_text};
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
    Globalization::{CSTR_EQUAL, CompareStringOrdinal},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_FILE_OBJECT,
        },
        CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl,
        INHERIT_ONLY_ACE, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        GetDriveTypeW, GetFileInformationByHandle, READ_CONTROL,
    },
    System::{
        SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
        WindowsProgramming::DRIVE_FIXED,
    },
};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn disk(path: &Path) -> Option<u8> {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) if path.is_absolute() => Some(letter),
        _ => None,
    }
}

// Compare whole components, ignoring the verbatim prefix Rust's canonicalize
// adds. CompareStringOrdinal uses Windows' case mapping, independent of locale.
fn starts_with(path: &Path, root: &Path) -> bool {
    if disk(path).is_none() || disk(path) != disk(root) {
        return false;
    }
    let mut parts = path.components().skip(2);
    root.components().skip(2).all(|part| {
        let Some(next) = parts.next() else {
            return false;
        };
        let a = wide(next.as_ref());
        let b = wide(part.as_ref());
        // SAFETY: both UTF-16 buffers are NUL terminated through the call.
        unsafe { CompareStringOrdinal(a.as_ptr(), -1, b.as_ptr(), -1, 1) == CSTR_EQUAL }
    })
}

// Resolve short names and junctions even when the last component is new.
fn resolved(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(real) = ancestor.canonicalize() {
            return real.join(path.strip_prefix(ancestor).unwrap());
        }
    }
    path.to_owned()
}

pub(super) fn inside(path: &Path, root: &Path) -> bool {
    starts_with(path, root) || starts_with(&resolved(path), &resolved(root))
}

pub(super) fn reparse(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn valid_name(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    !name.ends_with(['.', ' '])
        && !name.contains([':', '*', '?', '"', '<', '>', '|', '/'])
        && !matches!(
            base.as_str(),
            "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !matches!(
            base.strip_prefix("COM")
                .or_else(|| base.strip_prefix("LPT")),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        )
}

fn local_path(path: &Path) -> Result<(), Failure> {
    let drive = disk(path).ok_or(Failure::InvalidHome)?;
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    if path.as_os_str().len() > 4095
        || path.to_str().is_none_or(|s| s.chars().any(char::is_control))
        || path.components().skip(2).any(|p| {
            !matches!(p, Component::Normal(name) if name.to_str().is_some_and(valid_name))
        })
        // SAFETY: root holds a complete NUL-terminated drive root.
        || unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED
    {
        return Err(Failure::InvalidHome);
    }
    Ok(())
}

pub(super) fn validate_location(
    profile: &Path,
    path: &Path,
    protected: &[PathBuf],
) -> Result<(), Failure> {
    let parent = path.parent().ok_or(Failure::InvalidHome)?;
    local_path(path)?;
    local_path(profile)?;
    // Inspect from the volume down, before traversing a possible junction.
    for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        match fs::symlink_metadata(dir) {
            Ok(m) if m.is_dir() && !reparse(&m) => (),
            Err(e) if dir == path && e.kind() == ErrorKind::NotFound => break,
            _ => return Err(Failure::InvalidHome),
        }
        if !matches!(fs::symlink_metadata(dir.join(".git")), Err(e) if e.kind() == ErrorKind::NotFound)
        {
            return Err(Failure::InvalidHome);
        }
    }
    for other in protected {
        if inside(path, other) || inside(other, path) {
            return Err(Failure::InvalidHome);
        }
    }
    // Check both locations before first save can leave a marker behind.
    directory(profile, Access::Parent).map_err(|_| Failure::Permissions)?;
    directory(parent, Access::Parent).map_err(|_| Failure::Permissions)
}

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: each descriptor is a unique LocalAlloc result.
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn denied() -> io::Error {
    ErrorKind::PermissionDenied.into()
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Parent,
    Policy,
    Directory,
    Record,
}

fn verify(file: &File, access: Access) -> io::Result<()> {
    let user = current_user().map_err(|_| denied())?;
    let private = matches!(access, Access::Directory | Access::Record);
    // The setup user must never be able to supply their own system policy.
    let trusted = |sid: &str| {
        matches!(sid, "S-1-5-18" | "S-1-5-32-544") || (access != Access::Policy && sid == user)
    };
    let (mut owner, mut acl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    // SAFETY: GetSecurityInfo returns owner and ACL within the owned descriptor.
    // GetAce yields a validated ACE in that ACL. Only a simple allow ACE has
    // its mask and inline SID inspected, while the descriptor remains live.
    unsafe {
        if GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        ) != 0
        {
            return Err(denied());
        }
        let descriptor = Descriptor(descriptor);
        let owner = sid_text(owner).map_err(|_| denied())?;
        if acl.is_null() || !trusted(&owner) {
            return Err(denied());
        }
        if private {
            let mut control = 0;
            if owner != user
                || (*acl).AceCount != 1
                || GetSecurityDescriptorControl(descriptor.0, &mut control, &mut 0) == 0
                || control & SE_DACL_PROTECTED == 0
            {
                return Err(denied());
            }
        }
        for index in 0..(*acl).AceCount {
            let mut raw = null_mut();
            if GetAce(acl, index.into(), &mut raw) == 0 {
                return Err(denied());
            }
            let header = &*raw.cast::<ACE_HEADER>();
            let flags = u32::from(header.AceFlags);
            let kind = u32::from(header.AceType);
            if !private && (kind == ACCESS_DENIED_ACE_TYPE || flags & INHERIT_ONLY_ACE != 0) {
                continue;
            }
            if kind != ACCESS_ALLOWED_ACE_TYPE {
                return Err(denied());
            }
            let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
            let sid = sid_text((&raw mut (*ace).SidStart).cast()).map_err(|_| denied())?;
            if !private {
                // Untrusted principals may only read or traverse. They must
                // not be able to replace entries or change the DACL.
                if !trusted(&sid) && (*ace).Mask & !(FILE_GENERIC_READ | FILE_GENERIC_EXECUTE) != 0
                {
                    return Err(denied());
                }
            } else {
                let inherit = if access == Access::Directory {
                    OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
                } else {
                    0
                };
                if sid != user || flags != inherit || (*ace).Mask != FILE_ALL_ACCESS {
                    return Err(denied());
                }
            }
        }
    }
    Ok(())
}

fn directory(path: &Path, access: Access) -> io::Result<()> {
    let file = File::options()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || reparse(&meta) {
        return Err(denied());
    }
    verify(&file, access)
}

pub(super) fn check_dir(path: &Path) -> Result<(), Failure> {
    directory(path, Access::Directory).map_err(|_| Failure::Permissions)
}

fn create_private<T>(
    path: &Path,
    inherit: &str,
    create: impl FnOnce(*const u16, &SECURITY_ATTRIBUTES) -> io::Result<T>,
) -> io::Result<T> {
    let user = current_user().map_err(|_| denied())?;
    let sddl: Vec<_> = format!("O:{user}D:P(A;{inherit};FA;;;{user})\0")
        .encode_utf16()
        .collect();
    let mut descriptor = null_mut();
    // SAFETY: sddl is NUL terminated and the descriptor lives through create.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let descriptor = Descriptor(descriptor);
    create(
        wide(path).as_ptr(),
        &SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        },
    )
}

pub(super) fn create_dir(path: &Path) -> io::Result<()> {
    create_private(path, "OICI", |name, attrs| {
        // SAFETY: create_private supplies both inputs through the synchronous call.
        if unsafe { CreateDirectoryW(name, attrs) } == 0 {
            return Err(io::Error::last_os_error());
        }
        directory(path, Access::Directory)
    })
}

pub(super) fn create_file(path: &Path) -> io::Result<File> {
    local_path(path).map_err(|_| denied())?;
    directory(path.parent().ok_or_else(denied)?, Access::Parent)?;
    create_private(path, "", |name, attrs| {
        // SAFETY: inputs live through CreateFileW. Transfer the sole valid
        // handle to File before checking the applied ACL or writing bytes.
        let file = unsafe {
            let raw = CreateFileW(
                name,
                GENERIC_WRITE,
                0,
                attrs,
                CREATE_NEW,
                FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            File::from_raw_handle(raw)
        };
        verify(&file, Access::Record)?;
        Ok(file)
    })
}

fn open_checked(path: &Path, access: Access) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns the handle and info is writable throughout the call.
    if !meta.is_file()
        || reparse(&meta)
        || unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return Err(denied());
    }
    verify(&file, access)?;
    Ok(file)
}

pub(super) fn open_record(path: &Path) -> io::Result<File> {
    local_path(path).map_err(|_| denied())?;
    directory(path.parent().ok_or_else(denied)?, Access::Parent)?;
    open_checked(path, Access::Record)
}

// Match the pinned CLI's 64-bit policy source before invoking any config
// command. Even an anonymous configuration read can follow a config server.
fn standard_policy_source() -> bool {
    use windows_sys::{
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::{
                Com::CoTaskMemFree,
                Registry::{HKEY_LOCAL_MACHINE, RRF_RT_ANY, RRF_SUBKEY_WOW6464KEY, RegGetValueW},
            },
            UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath},
        },
        core::w,
    };
    // Query only for presence. A read error or any configured value,
    // including an unexpected type, prevents qualification.
    unsafe {
        let mut size = 0;
        if RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Policies\OpenAI\Codex"),
            w!("RequirementsPath"),
            RRF_RT_ANY | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            null_mut(),
            &mut size,
        ) != ERROR_FILE_NOT_FOUND
        {
            return false;
        }
        // A successful call supplies a COM-allocated, terminated path.
        let mut path = null_mut();
        let result = SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, null_mut(), &mut path);
        let standard = result == 0
            && !path.is_null()
            && CompareStringOrdinal(path, -1, w!(r"C:\ProgramData"), -1, 1) == CSTR_EQUAL;
        CoTaskMemFree(path.cast());
        standard
    }
}

// The caller supplies the pinned system location. Check both OpenAI and
// Codex, plus the file itself, without trusting a user-writable redirect.
pub(super) fn trusted_policy(path: &Path) -> bool {
    let Some(codex) = path.parent() else {
        return false;
    };
    let Some(openai) = codex.parent() else {
        return false;
    };
    standard_policy_source()
        && local_path(path).is_ok()
        && matches!(codex.join("config.toml").symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound)
        && openai
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !reparse(&m)))
        && directory(openai, Access::Policy).is_ok()
        && directory(codex, Access::Policy).is_ok()
        && open_checked(path, Access::Policy).is_ok()
}

pub(super) fn sync_dir(_: &Path) -> io::Result<()> {
    // Win32 has no directory fsync. The caller flushes each file handle.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn protected_home_and_record_are_create_only() {
        let temp = tempfile::tempdir().unwrap();
        let trusted = temp.path().join("trusted");
        create_dir(&trusted).unwrap();
        let profile = trusted.join("Axiom à");
        fs::create_dir(&profile).unwrap();
        let profile = profile.canonicalize().unwrap();
        let home = super::super::profile::proposed(&profile);
        validate_location(&profile, &home, std::slice::from_ref(&profile)).unwrap();
        create_dir(&home).unwrap();
        check_dir(&home).unwrap();
        assert_eq!(
            create_dir(&home).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );

        for path in [
            profile.join("worker-v1.json"),
            home.join(".axiom-worker-home"),
        ] {
            let mut file = create_file(&path).unwrap();
            file.write_all(b"first").unwrap();
            file.sync_all().unwrap();
            drop(file);
            assert_eq!(
                create_file(&path).unwrap_err().kind(),
                ErrorKind::AlreadyExists
            );
            let mut bytes = Vec::new();
            open_record(&path).unwrap().read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"first");
            fs::hard_link(&path, path.with_extension("alias")).unwrap();
            assert!(open_record(&path).is_err());
        }
    }

    #[test]
    fn inherited_permissions_are_never_adopted_or_repaired() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("private");
        create_dir(&parent).unwrap();
        let ordinary = parent.join("ordinary");
        fs::create_dir(&ordinary).unwrap();
        assert!(check_dir(&ordinary).is_err());
        assert_eq!(
            create_dir(&ordinary).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert!(check_dir(&ordinary).is_err());
        let record = ordinary.join("existing");
        fs::write(&record, b"unrelated").unwrap();
        assert!(open_record(&record).is_err());
        assert!(create_file(&record).is_err());
        assert_eq!(fs::read(&record).unwrap(), b"unrelated");
    }

    #[test]
    fn user_owned_policy_is_not_system_policy() {
        let temp = tempfile::tempdir().unwrap();
        let openai = temp.path().join("OpenAI");
        let codex = openai.join("Codex");
        let policy = codex.join("requirements.toml");
        create_dir(&openai).unwrap();
        create_dir(&codex).unwrap();
        drop(create_file(&policy).unwrap());
        assert!(!trusted_policy(&policy));
        assert!(open_checked(&policy, Access::Policy).is_err());
    }

    #[test]
    fn read_only_lock_is_exclusive_and_released_on_close() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("private");
        create_dir(&parent).unwrap();
        let lock = parent.join("worker.lock");
        drop(create_file(&lock).unwrap());
        let first = File::open(&lock).unwrap();
        let second = File::open(&lock).unwrap();
        first.try_lock().unwrap();
        assert!(matches!(
            second.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(first);
        second.try_lock().unwrap();
    }

    #[test]
    fn junctions_are_excluded_even_for_new_children() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let real = root.join("real");
        let alias = root.join("alias");
        create_dir(&real).unwrap();
        // Unlike symbolic links, local junctions need no developer privilege.
        // No path or user input is interpolated into the command.
        let output = std::process::Command::new("cmd.exe")
            .current_dir(root)
            .args(["/d", "/c", "mklink", "/j", "alias", "real"])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(inside(&alias.join("new"), &real));
        assert!(inside(&real.join("new"), &alias));
        assert!(check_dir(&alias).is_err());
        assert!(validate_location(root, &alias.join("new"), &[]).is_err());
        fs::remove_dir(&alias).unwrap();
        check_dir(&real).unwrap();
    }

    #[test]
    fn exclusion_handles_prefixes_case_devices_and_git_files() {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("Pròfile");
        fs::create_dir(&profile).unwrap();
        let real = profile.canonicalize().unwrap();
        let protected = std::slice::from_ref(&real);
        let alias = temp.path().join("PRÒFILE");
        assert!(inside(&alias, &real));
        assert!(inside(&alias.join("new"), &real));
        assert!(!inside(&temp.path().join("PRÒFILE-2"), &real));
        assert!(validate_location(&real, &alias.join("new"), protected).is_err());
        assert!(validate_location(&real, temp.path(), protected).is_err());
        for name in [
            "..",
            "com2.txt",
            "NUL",
            "home.",
            "home ",
            "path:stream",
            "a\nb",
        ] {
            assert!(validate_location(&real, &temp.path().join(name), protected).is_err());
        }
        assert!(disk(Path::new(r"\\server\share\home")).is_none());
        assert!(disk(Path::new(r"\\.\C:\home")).is_none());
        fs::write(temp.path().join(".git"), b"worktree").unwrap();
        assert!(validate_location(&real, &temp.path().join("new"), protected).is_err());
    }
}
