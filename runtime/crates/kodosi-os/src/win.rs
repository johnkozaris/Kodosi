#![allow(unsafe_code)]

use std::{
    ffi::{OsStr, c_void},
    io,
    os::windows::{
        ffi::OsStrExt as _,
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    },
    ptr,
    sync::OnceLock,
};

use windows_sys::{
    Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE, LocalFree},
        Security::{
            ACL,
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                GetSecurityInfo, SDDL_REVISION_1, SE_OBJECT_TYPE,
            },
            GetSecurityDescriptorDacl, GetTokenInformation, IsWellKnownSid,
            OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
            TOKEN_ACCESS_MASK, TOKEN_QUERY, TOKEN_USER, TokenUser, WinBuiltinAdministratorsSid,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::BOOL,
};

pub(crate) fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value
        .as_ref()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub(crate) fn win32_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code.cast_signed())
}

/// Whether a call worked, or the reason that Windows keeps for it.
pub(crate) fn worked(result: BOOL) -> io::Result<()> {
    (result != 0).ok_or_else(io::Error::last_os_error)
}

/// The handle that a call gave. It closes at the end.
pub(crate) fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The token of this program, for these uses.
pub(crate) fn own_token(uses: TOKEN_ACCESS_MASK) -> io::Result<OwnedHandle> {
    let mut token: HANDLE = ptr::null_mut();
    worked(unsafe { OpenProcessToken(GetCurrentProcess(), uses, &raw mut token) })?;
    owned(token)
}

pub(crate) struct Local(pub(crate) *mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

pub(crate) fn user_sid() -> io::Result<&'static str> {
    static SID: OnceLock<Option<String>> = OnceLock::new();
    SID.get_or_init(|| query_user_sid().ok())
        .as_deref()
        .ok_or_else(|| io::Error::other("Windows did not report the current user"))
}

fn query_user_sid() -> io::Result<String> {
    let token = own_token(TOKEN_QUERY)?;
    let handle = token.as_raw_handle();
    let mut length = 0u32;
    unsafe { GetTokenInformation(handle, TokenUser, ptr::null_mut(), 0, &raw mut length) };
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    let into = buffer.as_mut_ptr().cast();
    worked(unsafe { GetTokenInformation(handle, TokenUser, into, length, &raw mut length) })?;
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    sid_string(user.User.Sid)
}

fn sid_string(sid: PSID) -> io::Result<String> {
    let mut text: windows_sys::core::PWSTR = ptr::null_mut();
    worked(unsafe { ConvertSidToStringSidW(sid, &raw mut text) })?;
    let _owned = Local(text.cast());
    let mut length = 0;
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    Ok(String::from_utf16_lossy(unsafe {
        std::slice::from_raw_parts(text, length)
    }))
}

// Elevated processes create objects owned by Administrators rather than by the user.
pub(crate) fn owned_by_user(handle: HANDLE, kind: SE_OBJECT_TYPE) -> io::Result<bool> {
    let mut owner: PSID = ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    let status = unsafe {
        GetSecurityInfo(
            handle,
            kind,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut descriptor,
        )
    };
    if status != 0 {
        return Err(win32_error(status));
    }
    let _descriptor = Local(descriptor);
    if unsafe { IsWellKnownSid(owner, WinBuiltinAdministratorsSid) } != 0 {
        return Ok(true);
    }
    Ok(sid_string(owner)? == user_sid()?)
}

pub struct Descriptor(Local);

unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

impl Descriptor {
    pub(crate) fn private(rights: &str, inherit: bool, system: bool) -> io::Result<Self> {
        let sid = user_sid()?;
        let flags = if inherit { "OICI" } else { "" };
        let system = if system {
            format!("(A;{flags};{rights};;;SY)")
        } else {
            String::new()
        };
        Self::parse(&format!("D:P(A;{flags};{rights};;;{sid}){system}"))
    }

    pub(crate) fn user_only_folder() -> io::Result<Self> {
        let sid = user_sid()?;
        Self::parse(&format!("O:{sid}D:P(A;OICI;FA;;;{sid})"))
    }

    fn parse(sddl: &str) -> io::Result<Self> {
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        worked(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                ptr::null_mut(),
            )
        })?;
        Ok(Self(Local(descriptor)))
    }

    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(u32::MAX),
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: 0,
        }
    }

    pub(crate) fn dacl(&self) -> io::Result<*const ACL> {
        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl: *mut ACL = ptr::null_mut();
        worked(unsafe {
            GetSecurityDescriptorDacl(
                self.0.0,
                &raw mut present,
                &raw mut dacl,
                &raw mut defaulted,
            )
        })?;
        Ok(dacl.cast_const())
    }
}
