//! What the system knows of the programs that run.

use std::{
    ffi::OsString,
    os::windows::{
        ffi::OsStringExt as _,
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    },
    path::PathBuf,
    ptr,
};

use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation},
    Win32::{
        Foundation::LocalFree,
        System::{
            Diagnostics::Debug::ReadProcessMemory,
            Threading::{
                OpenProcess, PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32,
                PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
                QueryFullProcessImageNameW,
            },
        },
        UI::Shell::CommandLineToArgvW,
    },
};

use crate::{ProcessStart, program_identity};

/// Windows has no process groups.
pub const fn process_group(_pid: u32) -> Option<u32> {
    None
}

pub const fn open_files(_group: u32) -> Option<Vec<PathBuf>> {
    None
}

pub(super) fn image_identity(pid: u32) -> Option<&'static str> {
    let process = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let path = image_path(&process)?;
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    program_identity(&[stem])
}

fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
    let handle = unsafe { OpenProcess(access, 0, pid) };
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn image_path(process: &OwnedHandle) -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    if unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &raw mut length,
        )
    } == 0
    {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(
        buffer.get(..usize::try_from(length).ok()?)?,
    )))
}

const PARAMETERS: usize = 0x20;
const FOLDER: usize = 0x38;
const COMMAND_LINE: usize = 0x70;
const VARIABLES: usize = 0x80;
const VARIABLES_SIZE: usize = 0x3F0;
const MOST_VARIABLES: usize = 4 * 1024 * 1024;

pub fn process_start(pid: u32) -> Option<ProcessStart> {
    let process = open_process(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let program = image_path(&process)?;
    let mut basic = PROCESS_BASIC_INFORMATION::default();
    let mut returned = 0;
    let status = unsafe {
        NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessBasicInformation,
            (&raw mut basic).cast(),
            u32::try_from(size_of_val(&basic)).ok()?,
            &raw mut returned,
        )
    };
    if status < 0 {
        return None;
    }
    let memory = Memory(process);
    let parameters = word(
        &memory.read(basic.PebBaseAddress.addr() + PARAMETERS, 8)?,
        0,
    )?;
    let header = memory.read(parameters, VARIABLES_SIZE + 8)?;
    let variables = memory.read_some(
        word(&header, VARIABLES)?,
        word(&header, VARIABLES_SIZE)?.min(MOST_VARIABLES),
    )?;
    Some(ProcessStart {
        program,
        arguments: split_command_line(&memory.text(&header, COMMAND_LINE)?)?,
        variables: variable_pairs(&variables),
        directory: PathBuf::from(OsString::from_wide(&memory.text(&header, FOLDER)?)),
    })
}

struct Memory(OwnedHandle);

impl Memory {
    fn read(&self, address: usize, length: usize) -> Option<Vec<u8>> {
        self.read_some(address, length)
            .filter(|bytes| bytes.len() == length)
    }

    // `ReadProcessMemory` fails on a partial read across unmapped pages but still sets `read`.
    fn read_some(&self, address: usize, length: usize) -> Option<Vec<u8>> {
        let mut bytes = vec![0; length];
        let mut read = 0;
        unsafe {
            ReadProcessMemory(
                self.0.as_raw_handle(),
                ptr::without_provenance(address),
                bytes.as_mut_ptr().cast(),
                length,
                &raw mut read,
            )
        };
        bytes.truncate(read);
        (read > 0).then_some(bytes)
    }

    fn text(&self, header: &[u8], place: usize) -> Option<Vec<u16>> {
        let length = usize::from(u16::from_ne_bytes(
            header.get(place..place + 2)?.try_into().ok()?,
        ));
        if length == 0 {
            return Some(Vec::new());
        }
        Some(wide_units(&self.read(word(header, place + 8)?, length)?))
            .filter(|text| !text.contains(&0))
    }
}

fn word(bytes: &[u8], place: usize) -> Option<usize> {
    Some(usize::from_ne_bytes(
        bytes.get(place..place + 8)?.try_into().ok()?,
    ))
}

fn wide_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_ne_bytes(*pair))
        .collect()
}

fn split_command_line(line: &[u16]) -> Option<Vec<String>> {
    if line.is_empty() {
        return Some(Vec::new());
    }
    let line: Vec<u16> = line.iter().copied().chain(std::iter::once(0)).collect();
    let mut count = 0;
    let list = unsafe { CommandLineToArgvW(line.as_ptr(), &raw mut count) };
    if list.is_null() {
        return None;
    }
    let arguments = (0..usize::try_from(count).ok()?)
        .map(|index| {
            let argument = unsafe { *list.add(index) };
            let mut length = 0;
            while unsafe { *argument.add(length) } != 0 {
                length += 1;
            }
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(argument, length) })
        })
        .collect();
    unsafe { LocalFree(list.cast()) };
    Some(arguments)
}

fn variable_pairs(block: &[u8]) -> Vec<(String, String)> {
    wide_units(block)
        .split(|unit| *unit == 0)
        .take_while(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let entry = String::from_utf16_lossy(entry);
            let (name, value) = entry.split_once('=')?;
            (!name.is_empty()).then(|| (name.to_owned(), value.to_owned()))
        })
        .collect()
}
