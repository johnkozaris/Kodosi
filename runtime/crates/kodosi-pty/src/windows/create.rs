//! How Windows starts a program in a console and a job.

use std::{
    ffi::c_void,
    io,
    os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    path::Path,
    ptr,
};

use windows_sys::Win32::System::{
    Console::{HPCON, SetConsoleCtrlHandler},
    Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread,
        STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    },
};

use super::{conpty::Console, job::Job, wide};
use crate::{KodosiError, Result};

/// What tells a new process which console is its own.
struct ConsoleAttribute(Vec<u64>);

impl ConsoleAttribute {
    fn of(console: &Console) -> io::Result<Self> {
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut bytes) };
        let mut storage = vec![0u64; bytes.div_ceil(8)];
        let list = storage.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut bytes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut attribute = Self(storage);
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attribute.list(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                console.handle() as *const c_void,
                size_of::<HPCON>(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if updated == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(attribute)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for ConsoleAttribute {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

pub(super) fn create_process(
    console: &Console,
    job: &Job,
    application: &Path,
    line: &mut [u16],
    environment: &[u16],
    directory: Option<&Path>,
) -> Result<(OwnedHandle, u32)> {
    let mut attribute = ConsoleAttribute::of(console)?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = attribute.list();
    let mut information = PROCESS_INFORMATION::default();
    let application = wide(application.as_os_str());
    let directory = directory.map(|directory| wide(directory.as_os_str()));
    // A new process inherits whether its parent ignores Control-C.
    unsafe { SetConsoleCtrlHandler(None, 0) };
    // Windows refuses a job startup attribute for a packaged app while another instance runs.
    if unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            environment.as_ptr().cast(),
            directory.as_ref().map_or(ptr::null(), Vec::as_ptr),
            &raw const startup.StartupInfo,
            &raw mut information,
        )
    } == 0
    {
        return Err(not_started(&io::Error::last_os_error()));
    }
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.hProcess),
            OwnedHandle::from_raw_handle(information.hThread),
        )
    };
    let begun = job.add(&process).and_then(|()| {
        if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    });
    if let Err(error) = begun {
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(not_started(&error));
    }
    Ok((process, information.dwProcessId))
}

fn not_started(error: &io::Error) -> KodosiError {
    KodosiError::Spawn(format!("could not start the program: {error}"))
}
