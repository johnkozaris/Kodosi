use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[cfg(target_os = "linux")]
pub(super) fn birth(pid: u32) -> Option<(u64, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    if matches!(fields.next()?, "Z" | "X") {
        return None;
    }
    let parent = fields.next()?.parse().ok()?;
    Some((fields.nth(17)?.parse().ok()?, parent))
}

#[cfg(target_os = "linux")]
pub(super) fn executable(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn birth(pid: u32) -> Option<(u64, u32)> {
    use nix::libc::{PROC_PIDTBSDINFO, proc_bsdinfo, proc_pidinfo};
    let pid = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    let mut info = std::mem::MaybeUninit::<proc_bsdinfo>::uninit();
    let size = i32::try_from(size_of::<proc_bsdinfo>()).ok()?;
    // SAFETY: proc_pidinfo initializes one proc_bsdinfo only on a full-size return.
    let count = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    if count != size {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some((
        info.pbi_start_tvsec
            .checked_mul(1_000_000)?
            .checked_add(info.pbi_start_tvusec)?,
        info.pbi_ppid,
    ))
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn executable(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    let mut path = vec![0u8; 4096];
    // SAFETY: the buffer has the supplied capacity and is only read up to the returned length.
    let n = unsafe {
        nix::libc::proc_pidpath(i32::try_from(pid).ok()?, path.as_mut_ptr().cast(), 4096)
    };
    path.truncate(usize::try_from(n).ok()?);
    (!path.is_empty()).then(|| PathBuf::from(OsString::from_vec(path)))
}

pub(super) fn find_executables<'a>(
    name: &'a str,
    paths: &'a OsStr,
) -> impl Iterator<Item = PathBuf> + 'a {
    std::env::split_paths(paths).filter_map(move |directory| {
        let path = directory.join(name);
        crate::fs::is_executable(&path)
            .then(|| crate::fs::canonicalize(&path).ok())
            .flatten()
    })
}

pub fn default_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|shell| Path::new(shell).is_absolute())
        .map_or_else(|| PathBuf::from("/bin/sh"), PathBuf::from)
}

#[cfg(target_os = "linux")]
pub fn session_environment() -> Option<Vec<(OsString, OsString)>> {
    const SYSTEMD: (&str, &str, &str) = (
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    );
    let variables: Vec<String> = crate::bus::ask_session(async |bus| {
        crate::bus::property(bus, SYSTEMD, "Environment").await
    })?;
    let named = variables.iter().filter_map(|own| own.split_once('='));
    let named = named.map(|(name, value)| (name.into(), value.into()));
    Some(named.collect())
}

#[cfg(not(target_os = "linux"))]
pub const fn session_environment() -> Option<Vec<(OsString, OsString)>> {
    None
}

pub struct EndRequest(tokio::signal::unix::Signal);

impl EndRequest {
    pub fn new() -> std::io::Result<Self> {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).map(Self)
    }

    pub async fn received(&mut self) {
        self.0.recv().await;
    }
}

pub fn detach(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

// The host keeps several files open for every terminal. Its children keep the
// caller's limit, in particular programs which use select().
static INHERITED_FILES: OnceLock<Rlimit> = OnceLock::new();

pub fn raise_open_file_limit() -> std::io::Result<()> {
    let given = getrlimit(Resource::Nofile);
    let target = given.maximum.unwrap_or(10_240).min(10_240);
    if given.current.is_some_and(|n| n < target) {
        INHERITED_FILES.get_or_init(|| given);
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(target),
                ..given
            },
        )?;
    }
    Ok(())
}

#[allow(unsafe_code)]
pub fn without_terminal(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt as _;
    unsafe {
        command.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into));
    }
    prepare_child(command);
}

#[allow(unsafe_code)]
pub fn prepare_child(command: &mut std::process::Command) {
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, sigaction};
    use std::os::unix::process::CommandExt as _;
    unsafe {
        command.pre_exec(|| {
            let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
            for signal in Signal::iterator()
                .filter(|signal| !matches!(signal, Signal::SIGKILL | Signal::SIGSTOP))
            {
                sigaction(signal, &default)?;
            }
            SigSet::empty().thread_set_mask()?;
            if let Some(limit) = INHERITED_FILES.get() {
                setrlimit(Resource::Nofile, *limit)?;
            }
            Ok(())
        });
    }
}

#[allow(unsafe_code)]
pub fn reset_signals() {
    use nix::sys::signal::{SigHandler, SigSet, Signal, signal};
    let _ = SigSet::empty().thread_set_mask();
    let _ = unsafe { signal(Signal::SIGPIPE, SigHandler::SigIgn) };
}

pub struct Group(u32);

impl Group {
    pub const fn of(pid: u32) -> std::io::Result<Self> {
        Ok(Self(pid))
    }

    pub fn end(&self, force: bool) {
        end_group(self.0, force);
    }
}

pub fn end_group(leader: u32, force: bool) {
    let Some(leader) = i32::try_from(leader)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return;
    };
    let signal = if force {
        rustix::process::Signal::KILL
    } else {
        rustix::process::Signal::TERM
    };
    let _ = rustix::process::kill_process_group(leader, signal);
}

pub fn is_running(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    rustix::process::test_kill_process(pid) != Err(rustix::io::Errno::SRCH)
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn computer_name() -> Option<String> {
    use core_foundation::{
        base::TCFType as _,
        string::{CFString, CFStringRef},
    };

    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCDynamicStoreCopyComputerName(
            store: *const std::ffi::c_void,
            encoding: *mut u32,
        ) -> CFStringRef;
    }
    let name = unsafe { SCDynamicStoreCopyComputerName(std::ptr::null(), std::ptr::null_mut()) };
    (!name.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(name) }.to_string())
}

#[cfg(not(target_os = "macos"))]
pub(super) fn computer_name() -> Option<String> {
    host_name()
}

pub(super) fn host_name() -> Option<String> {
    rustix::system::uname()
        .nodename()
        .to_str()
        .ok()
        .map(str::to_owned)
}

pub const fn allow_foreground(_pid: u32) {}

#[cfg(test)]
mod tests {
    use nix::sys::signal::{SigHandler, SigSet, Signal, signal};
    use std::{io::Write as _, os::unix::process::ExitStatusExt as _};

    #[test]
    fn a_program_started_without_a_terminal_ends_on_a_signal_its_host_blocks() {
        let status = std::thread::spawn(|| {
            SigSet::from(Signal::SIGTERM).thread_block().unwrap();
            let mut program = std::process::Command::new("/bin/sh");
            program.args(["-c", "kill -TERM $$; exec sleep 5"]);
            super::without_terminal(&mut program);
            program.status().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(status.signal(), Some(Signal::SIGTERM as i32));
    }

    #[test]
    #[allow(unsafe_code)]
    fn a_program_started_with_blocked_signals_hears_them_and_survives_a_closed_pipe() {
        const NAME: &str = "process::unix::tests::a_program_started_with_blocked_signals_hears_them_and_survives_a_closed_pipe";
        const CHILD: &str = "KODOSI_TEST_BLOCKED_SIGNALS";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--test-threads=1"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        }
        unsafe { signal(Signal::SIGPIPE, SigHandler::SigDfl) }.unwrap();
        SigSet::from_iter([Signal::SIGCHLD, Signal::SIGTERM])
            .thread_block()
            .unwrap();
        super::reset_signals();
        let mask = SigSet::thread_get_mask().unwrap();
        assert!(!mask.contains(Signal::SIGCHLD) && !mask.contains(Signal::SIGTERM));
        let (reader, mut writer) = std::io::pipe().unwrap();
        drop(reader);
        assert_eq!(
            writer.write_all(b"x").unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );
    }
}
