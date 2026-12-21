use super::{Error, Path, key};
use std::{
    mem::{size_of, size_of_val},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::Command,
    ptr::null_mut,
};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_PIPE_BUSY, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
        },
        GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
        SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::Threading::{
        CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, GetCurrentProcess, OpenProcessToken,
    },
};

/// # Safety
/// The token or security descriptor containing `sid` must remain live.
pub(crate) unsafe fn sid_text(sid: PSID) -> Result<String, Error> {
    let mut text = null_mut();
    // SAFETY: callers hold the token or descriptor containing the SID.
    // The returned LocalAlloc string is NUL terminated and freed once.
    unsafe {
        if sid.is_null() || ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(Error::Unauthorized);
        }
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let result = String::from_utf16(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        result.map_err(|_| Error::Unauthorized)
    }
}

pub(crate) fn current_user() -> Result<String, Error> {
    let mut token = null_mut();
    // SAFETY: storage is pointer-aligned and holds TOKEN_USER plus the
    // maximum inline SID. Read it only on successful token inspection.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(Error::Unauthorized);
        }
        let mut storage = [0usize;
            (size_of::<TOKEN_USER>() + SECURITY_MAX_SID_SIZE as usize).div_ceil(size_of::<usize>())];
        let data = storage.as_mut_ptr().cast::<TOKEN_USER>();
        let ok = GetTokenInformation(
            token,
            TokenUser,
            data.cast(),
            size_of_val(&storage) as u32,
            &mut 0,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(Error::Unauthorized);
        }
        sid_text((*data).User.Sid)
    }
}

fn address(profile: &Path) -> String {
    format!(r"\\.\pipe\axiom-{}", key(profile))
}

pub(crate) async fn connect(profile: &Path) -> Result<NamedPipeClient, Error> {
    let name = address(profile);
    let client = loop {
        match ClientOptions::new().open(&name) {
            Ok(client) => break client,
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                // A concurrent client took the pending instance. No request
                // bytes have been written yet. The caller bounds this wait.
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            Err(_) => return Err(Error::Unavailable),
        }
    };
    // Reject a pipe squatter before sending application data. GetSecurityInfo
    // returns the owner's SID inside the same allocated descriptor.
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: client owns a valid handle and all output pointers live through the call.
    let actual = unsafe {
        if GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        ) != 0
        {
            return Err(Error::Unauthorized);
        }
        let actual = sid_text(owner);
        LocalFree(descriptor);
        actual?
    };
    if actual != current_user()? {
        return Err(Error::Unauthorized);
    }
    Ok(client)
}

pub(crate) struct Listener {
    name: String,
    next: NamedPipeServer,
}

impl Listener {
    fn create(name: &str, first: bool) -> Result<NamedPipeServer, Error> {
        let user = current_user()?;
        // Explicit owner and protected DACL. No default Everyone/Anonymous ACE.
        let sddl: Vec<_> = format!("O:{user}D:P(A;;GA;;;{user})\0")
            .encode_utf16()
            .collect();
        let mut descriptor = null_mut();
        // SAFETY: SDDL is NUL terminated. CreateNamedPipe copies the descriptor
        // synchronously and never inherits the returned handle into a child.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            ) == 0
            {
                return Err(Error::Unauthorized);
            }
            let mut attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let server = ServerOptions::new()
                .reject_remote_clients(true)
                .first_pipe_instance(first)
                .create_with_security_attributes_raw(name, (&raw mut attrs).cast());
            LocalFree(descriptor);
            server.map_err(|_| Error::Unavailable)
        }
    }

    pub(crate) fn bind(profile: &Path) -> Result<Self, Error> {
        let name = address(profile);
        let next = Self::create(&name, true)?;
        Ok(Self { name, next })
    }

    pub(crate) async fn accept(&mut self) -> Result<NamedPipeServer, Error> {
        self.next.connect().await.map_err(|_| Error::Unavailable)?;
        let next = Self::create(&self.name, false)?;
        Ok(std::mem::replace(&mut self.next, next))
    }
}

pub(crate) fn detach(command: &mut Command) {
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}
