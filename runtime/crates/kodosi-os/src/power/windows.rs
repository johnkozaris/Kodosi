#![allow(unsafe_code)]

use std::{
    io,
    os::windows::io::{AsRawHandle as _, OwnedHandle},
    ptr,
};

use windows_sys::Win32::{
    Foundation::LUID,
    Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    },
    System::{
        Power::{
            GetPwrCapabilities, GetSystemPowerStatus, IsPwrSuspendAllowed, PowerClearRequest,
            PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
            SYSTEM_POWER_CAPABILITIES, SYSTEM_POWER_STATUS, SetSuspendState,
        },
        Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0},
    },
    UI::WindowsAndMessaging::{
        HWND_BROADCAST, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SYSCOMMAND,
    },
};

use crate::win;

const REQUEST_CONTEXT_VERSION: u32 = 0;
const MONITOR_OFF: isize = 2;
const MESSAGE_WAIT_MS: u32 = 2000;

pub struct Awake(OwnedHandle);

impl Awake {
    pub fn hold(reason: &str) -> io::Result<Self> {
        let mut reason = win::wide(reason);
        let context = REASON_CONTEXT {
            Version: REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: reason.as_mut_ptr(),
            },
        };
        let request = win::owned(unsafe { PowerCreateRequest(&raw const context) })?;
        let kind = PowerRequestSystemRequired;
        win::worked(unsafe { PowerSetRequest(request.as_raw_handle(), kind) })?;
        Ok(Self(request))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { PowerClearRequest(self.0.as_raw_handle(), PowerRequestSystemRequired) };
    }
}

pub fn sleeps_with_its_screen() -> bool {
    let mut capabilities = SYSTEM_POWER_CAPABILITIES::default();
    unsafe { GetPwrCapabilities(&raw mut capabilities) != 0 && capabilities.AoAc != 0 }
}

pub fn on_battery() -> bool {
    const AC_OFFLINE: u8 = 0;
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&raw mut status) != 0 && status.ACLineStatus == AC_OFFLINE }
}

pub fn can_sleep() -> io::Result<()> {
    if unsafe { IsPwrSuspendAllowed() } != 0 || sleeps_with_its_screen() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Windows has no sleep state on this computer",
        ))
    }
}

pub fn sleep() -> io::Result<super::Sleep> {
    if unsafe { IsPwrSuspendAllowed() } != 0 {
        allow_shutdown()?;
        let ended = unsafe { SetSuspendState(0, 0, 0) };
        win::worked(ended.into()).map(|()| super::Sleep::Ended)
    } else if sleeps_with_its_screen() {
        let mut result = 0;
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SYSCOMMAND,
                SC_MONITORPOWER as usize,
                MONITOR_OFF,
                SMTO_ABORTIFHUNG,
                MESSAGE_WAIT_MS,
                &raw mut result,
            );
        }
        Ok(super::Sleep::Starts)
    } else {
        can_sleep().map(|()| super::Sleep::Starts)
    }
}

fn allow_shutdown() -> io::Result<()> {
    let token = win::own_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY)?;
    let mut privilege = LUID::default();
    win::worked(unsafe {
        LookupPrivilegeValueW(ptr::null(), SE_SHUTDOWN_NAME, &raw mut privilege)
    })?;
    let wanted = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: privilege,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    win::worked(unsafe {
        AdjustTokenPrivileges(
            token.as_raw_handle(),
            0,
            &raw const wanted,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    })
}
