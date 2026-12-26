//! The programs of a terminal on Windows. They live in one job and end with it.

use std::{
    collections::HashMap,
    io,
    os::windows::io::{AsRawHandle as _, OwnedHandle},
    ptr,
};

use windows_sys::Win32::{
    Foundation::ERROR_MORE_DATA,
    System::JobObjects::{
        AssignProcessToJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
        QueryInformationJobObject, TerminateJobObject,
    },
};

use super::processes::image_name;
use crate::Known;

const MOST_PROCESSES: usize = 4096;

#[derive(Debug)]
pub(super) struct Job(OwnedHandle);

impl Job {
    pub(super) fn new() -> io::Result<Self> {
        kodosi_os::process::closing_job().map(Self)
    }

    pub(super) fn add(&self, process: &OwnedHandle) -> io::Result<()> {
        done(unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), process.as_raw_handle()) })
    }

    pub(super) fn end(&self) -> io::Result<()> {
        done(unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) })
    }

    pub(super) fn processes(&self) -> Vec<u32> {
        let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
            / size_of::<usize>();
        let mut capacity = 32;
        loop {
            let mut buffer = vec![0usize; header + capacity];
            let bytes = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(u32::MAX);
            let read = done(unsafe {
                QueryInformationJobObject(
                    self.0.as_raw_handle(),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    bytes,
                    ptr::null_mut(),
                )
            });
            let more = match read {
                Ok(()) => false,
                Err(error) if error.raw_os_error() == Some(ERROR_MORE_DATA.cast_signed()) => true,
                Err(_) => return Vec::new(),
            };
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let assigned = list.NumberOfAssignedProcesses as usize;
            let listed = (list.NumberOfProcessIdsInList as usize).min(capacity);
            if (more || assigned > listed) && capacity < MOST_PROCESSES {
                capacity = (capacity * 2).min(MOST_PROCESSES);
                continue;
            }
            return buffer[header..header + listed]
                .iter()
                .filter_map(|pid| u32::try_from(*pid).ok())
                .collect();
        }
    }
}

fn done(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The programs that ran in a terminal so far.
#[derive(Debug, Default)]
pub(super) struct Programs {
    names: HashMap<u32, Option<&'static str>>,
    busy: bool,
    times: u32,
}

/// Who runs in a terminal now.
pub(super) struct Running {
    pub(super) known: Option<(u32, &'static str)>,
    /// How often other programs came to the first one. None while it is alone.
    pub(super) others: Option<u32>,
}

impl Programs {
    pub(super) fn look(&mut self, first: u32, processes: &[u32], known: Known) -> Running {
        self.names.retain(|pid, _| processes.contains(pid));
        let (own, others): (Vec<u32>, Vec<u32>) = processes.iter().partition(|pid| **pid == first);
        let known = own.iter().chain(&others).find_map(|pid| {
            let name = self.names.entry(*pid);
            let name = *name.or_insert_with(|| known(&[image_name(*pid)?]));
            name.map(|name| (*pid, name))
        });
        let busy = !others.is_empty();
        if busy && !self.busy {
            self.times = self.times.wrapping_add(1);
        }
        self.busy = busy;
        Running {
            known,
            others: busy.then_some(self.times),
        }
    }
}
