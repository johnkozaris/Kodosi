use std::{io, path::PathBuf};

use super::{MAX_OPEN_FILES, process_belongs_to_session};

pub(crate) fn session_processes(session: u32) -> io::Result<Vec<i32>> {
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut capacity = usize::try_from(count).unwrap_or(0).saturating_add(256);
    let pids = loop {
        let mut pids = vec![0_i32; capacity];
        let bytes = i32::try_from(std::mem::size_of_val(pids.as_slice()))
            .map_err(|_| io::Error::other("process list exceeds its native bound"))?;
        let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        if count < 0 {
            return Err(io::Error::last_os_error());
        }
        let count =
            usize::try_from(count).map_err(|_| io::Error::other("invalid process count"))?;
        if count < capacity {
            pids.truncate(count);
            break pids;
        }
        capacity = capacity
            .checked_mul(2)
            .filter(|value| *value <= 1_048_576)
            .ok_or_else(|| io::Error::other("process list did not stabilize"))?;
    };
    let mut processes = Vec::new();
    for pid in pids {
        if !process_belongs_to_session(pid, session) {
            continue;
        }
        let mut info = libc::proc_bsdinfo::default();
        let size = i32::try_from(std::mem::size_of_val(&info))
            .map_err(|_| io::Error::other("invalid native process info size"))?;
        let read = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size)
        };
        if read != size {
            if process_belongs_to_session(pid, session) {
                processes.push(pid);
            }
            continue;
        }
        if info.pbi_status != libc::SZOMB {
            processes.push(pid);
        }
    }
    Ok(processes)
}

pub(crate) fn process_directory(pid: u32) -> Option<PathBuf> {
    let mut info = libc::proc_vnodepathinfo::default();
    let size = i32::try_from(std::mem::size_of_val(&info)).ok()?;
    let result = unsafe {
        libc::proc_pidinfo(
            i32::try_from(pid).ok()?,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if result != size {
        return None;
    }
    vnode_path(&info.pvi_cdir)
}

fn vnode_path(vnode: &libc::vnode_info_path) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let bytes = vnode
        .vip_path
        .iter()
        .flatten()
        .take_while(|byte| **byte != 0)
        .map(|byte| byte.to_ne_bytes()[0])
        .collect::<Vec<_>>();
    (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

const MAX_GROUP_PROCESSES: usize = 1024;

const PROC_PIDFDVNODEPATHINFO: i32 = 2;

#[derive(Default)]
#[repr(C)]
struct VnodeFileInfo {
    _file: [u64; 3],
    vnode: libc::vnode_info_path,
}

pub fn open_files(group: u32) -> Option<Vec<PathBuf>> {
    let mut pids = vec![0_i32; MAX_GROUP_PROCESSES];
    let bytes = i32::try_from(std::mem::size_of_val(pids.as_slice())).ok()?;
    let count = unsafe {
        libc::proc_listpgrppids(i32::try_from(group).ok()?, pids.as_mut_ptr().cast(), bytes)
    };
    pids.truncate(usize::try_from(count).ok()?);
    Some(
        pids.into_iter()
            .flat_map(process_files)
            .take(MAX_OPEN_FILES)
            .collect(),
    )
}

fn process_files(pid: i32) -> Vec<PathBuf> {
    let entry = std::mem::size_of::<libc::proc_fdinfo>();
    let needed =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    let entries = usize::try_from(needed).unwrap_or(0) / entry;
    let mut descriptors = vec![libc::proc_fdinfo::default(); entries.min(MAX_OPEN_FILES)];
    let Ok(bytes) = i32::try_from(std::mem::size_of_val(descriptors.as_slice())) else {
        return Vec::new();
    };
    let filled = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            descriptors.as_mut_ptr().cast(),
            bytes,
        )
    };
    descriptors.truncate(usize::try_from(filled).unwrap_or(0) / entry);
    descriptors
        .iter()
        .filter(|descriptor| i32::try_from(descriptor.proc_fdtype) == Ok(libc::PROX_FDTYPE_VNODE))
        .filter_map(|descriptor| {
            let mut info = VnodeFileInfo::default();
            let size = i32::try_from(std::mem::size_of_val(&info)).ok()?;
            let read = unsafe {
                libc::proc_pidfdinfo(
                    pid,
                    descriptor.proc_fd,
                    PROC_PIDFDVNODEPATHINFO,
                    (&raw mut info).cast(),
                    size,
                )
            };
            (read == size).then(|| vnode_path(&info.vnode)).flatten()
        })
        .collect()
}

pub(crate) fn process_arguments(pid: u32) -> Option<Vec<String>> {
    process_strings(pid, false).map(|(arguments, _)| arguments)
}

pub(crate) fn process_details(pid: u32) -> Option<(Vec<String>, Vec<String>)> {
    process_strings(pid, true)
}

fn process_strings(pid: u32, include_environment: bool) -> Option<(Vec<String>, Vec<String>)> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    let mut needed = 0;
    let sized = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &raw mut needed,
            std::ptr::null_mut(),
            0,
        )
    };
    if sized != 0 || needed < 4 {
        return None;
    }
    let mut length = needed.min(256 * 1024);
    let mut bytes = vec![0_u8; length];
    let result = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            bytes.as_mut_ptr().cast(),
            &raw mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if result != 0 || length < 4 {
        return None;
    }
    bytes.truncate(length);
    let count = i32::from_ne_bytes(bytes[..4].try_into().ok()?);
    if !(1..=4096).contains(&count) {
        return None;
    }
    let mut cursor = 4 + bytes[4..].iter().position(|byte| *byte == 0)?;
    while bytes.get(cursor) == Some(&0) {
        cursor += 1;
    }
    let mut arguments = Vec::with_capacity(usize::try_from(count).ok()?);
    for _ in 0..count {
        let end = cursor + bytes.get(cursor..)?.iter().position(|byte| *byte == 0)?;
        arguments.push(String::from_utf8_lossy(&bytes[cursor..end]).into_owned());
        cursor = end + 1;
    }
    if !include_environment {
        return Some((arguments, Vec::new()));
    }
    let mut environment = Vec::new();
    while let Some(rest) = bytes.get(cursor..) {
        let length = rest
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(rest.len());
        if length == 0 {
            break;
        }
        environment.push(String::from_utf8_lossy(&rest[..length]).into_owned());
        cursor += length + 1;
    }
    Some((arguments, environment))
}

pub(super) fn process_program(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe {
        libc::proc_pidpath(
            i32::try_from(pid).ok()?,
            path.as_mut_ptr().cast(),
            u32::try_from(path.len()).ok()?,
        )
    };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(path)))
}
