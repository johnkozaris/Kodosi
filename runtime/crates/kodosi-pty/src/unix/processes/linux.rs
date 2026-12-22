use std::{io, path::PathBuf};

use super::{MAX_OPEN_FILES, process_belongs_to_session, process_group};

pub(super) fn session_processes(session: u32) -> io::Result<Vec<i32>> {
    let mut processes = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        if process_belongs_to_session(pid, session)
            && process_is_live(std::fs::read_to_string(entry.path().join("stat")))?
        {
            processes.push(pid);
        }
    }
    Ok(processes)
}

fn process_is_live(stat: io::Result<String>) -> io::Result<bool> {
    match stat {
        Ok(stat) => {
            let state = stat
                .rsplit_once(')')
                .and_then(|(_, fields)| fields.split_whitespace().next());
            Ok(!matches!(state, Some("Z" | "X")))
        }
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.raw_os_error() == Some(libc::ESRCH) =>
        {
            Ok(false)
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(true),
        Err(error) => Err(error),
    }
}

pub(super) fn process_directory(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

pub fn open_files(group: u32) -> Option<Vec<PathBuf>> {
    let processes = std::fs::read_dir("/proc").ok()?;
    Some(
        processes
            .flatten()
            .filter(|process| {
                process
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse().ok())
                    .and_then(process_group)
                    == Some(group)
            })
            .filter_map(|process| std::fs::read_dir(process.path().join("fd")).ok())
            .flat_map(|descriptors| {
                descriptors
                    .flatten()
                    .filter_map(|descriptor| std::fs::read_link(descriptor.path()).ok())
            })
            .filter(|path| path.is_absolute())
            .take(MAX_OPEN_FILES)
            .collect(),
    )
}

pub(super) fn process_arguments(pid: u32) -> Option<Vec<String>> {
    Some(strings(
        &std::fs::read(format!("/proc/{pid}/cmdline")).ok()?,
    ))
}

pub(super) fn process_details(pid: u32) -> Option<(Vec<String>, Vec<String>)> {
    Some((
        process_arguments(pid)?,
        strings(&std::fs::read(format!("/proc/{pid}/environ")).ok()?),
    ))
}

fn strings(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}

pub(super) fn process_program(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}
