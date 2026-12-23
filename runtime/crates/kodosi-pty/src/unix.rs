//! The terminal of a program on Unix.

use std::{
    env, io,
    os::fd::{AsFd, AsRawFd, OwnedFd},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use nix::{
    errno::Errno,
    pty::openpty,
    sys::signal::{Signal, kill, killpg},
    unistd::{self, Pid},
};
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::{FdFlags, fcntl_setfd},
    termios::{LocalModes, tcgetattr, tcgetpgrp, tcsetwinsize},
};
use tokio::{
    io::{Interest, Ready, unix::AsyncFd},
    process::{Child, Command},
};

use super::{
    Foreground, KodosiError, Result, ShutdownStage, Start, Transfer, WaitOutcome, program_identity,
    prompt_marks,
};

mod processes;
pub use processes::{open_files, process_group, process_session, process_start};
use processes::{
    process_arguments, process_belongs_to_session, process_details, process_directory,
    session_processes, variable,
};

static OPEN_PTY: Mutex<()> = Mutex::new(());

#[derive(Debug)]
pub struct PtyReader {
    fd: AsyncFd<OwnedFd>,
}

impl PtyReader {
    fn new(fd: OwnedFd) -> io::Result<Self> {
        fcntl_setfl(&fd, fcntl_getfl(&fd)? | OFlags::NONBLOCK)?;
        // SAFETY: AsyncFd owns this descriptor exclusively until deregistration.
        Ok(Self {
            fd: unsafe { AsyncFd::register(fd) }?,
        })
    }

    pub const fn write_in_flight(&self) -> bool {
        false
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let mut guard = self.fd.readable().await?;
            match guard.try_io(|inner| Ok(rustix::io::read(inner.get_ref(), &mut *buf)?)) {
                Ok(Ok(bytes_read)) => return Ok(bytes_read),
                Ok(Err(error)) => return Err(error),
                Err(_would_block) => continue,
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub async fn read_rest(&mut self, buf: &mut [u8], mut filled: usize) -> usize {
        const PIECE: usize = 1024;
        if filled < PIECE || filled >= buf.len() {
            return filled;
        }
        let start = std::time::Instant::now();
        let mut retries = 0;
        while filled < buf.len() && start.elapsed() < super::REST_OF_WRITE {
            match rustix::io::read(self.fd.get_ref(), &mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => {
                    filled += n;
                    if n < PIECE {
                        break;
                    }
                    retries = 0;
                }
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) if retries < 32 => {
                    retries += 1;
                }
                Err(_) => break,
            }
        }
        filled
    }

    pub async fn transfer(
        &mut self,
        read: &mut [u8],
        write: Option<&[u8]>,
    ) -> io::Result<Transfer> {
        let interest = if write.is_some() {
            Interest::READABLE | Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        loop {
            let mut guard = self.fd.ready(interest).await?;
            let ready = guard.ready();
            if let Some(bytes) = write
                && ready.is_writable()
            {
                match rustix::io::write(guard.get_inner(), bytes) {
                    Ok(0) | Err(rustix::io::Errno::AGAIN) => {
                        guard.clear_ready_matching(Ready::WRITABLE);
                    }
                    Ok(count) => return Ok(Transfer::Wrote(count)),
                    Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if ready.is_readable() {
                match rustix::io::read(guard.get_inner(), &mut *read) {
                    Ok(count) => return Ok(Transfer::Read(count)),
                    Err(rustix::io::Errno::AGAIN) => guard.clear_ready_matching(Ready::READABLE),
                    Err(rustix::io::Errno::INTR) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct KodosiPty {
    master: OwnedFd,
    child_pid: u32,
    child: Option<Child>,
}

impl KodosiPty {
    pub fn spawn(start: Start<'_>) -> Result<(Self, PtyReader)> {
        start.check_directory()?;
        let program = resolve_program(start.program, start.directory).ok_or_else(|| {
            KodosiError::Spawn(format!("command not found: {}", start.program.display()))
        })?;

        let terminal = {
            let _serial = OPEN_PTY.lock().unwrap_or_else(PoisonError::into_inner);
            openpty(None, None).map_err(open_failure)?
        };
        set_terminal_size(&terminal.master, start.cols, start.rows, None, None)?;
        for descriptor in [&terminal.master, &terminal.slave] {
            fcntl_setfd(descriptor, FdFlags::CLOEXEC).map_err(io::Error::from)?;
        }
        let reader = PtyReader::new(terminal.master.try_clone()?)?;

        let mut command = Command::new(&program);
        command.args(start.arguments);
        let login_shell = login_shell_name(&program).filter(|_| start.arguments.is_empty());
        if let Some(shell) = login_shell {
            command.arg0(format!("-{shell}"));
            command.env("SHELL", &program);
        }
        if let Some(directory) = start.directory {
            command.current_dir(directory);
        }
        if env::var_os("LANG").is_none() && env::var_os("LC_ALL").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
        command
            .env_remove("TERMINFO")
            .envs(super::TERMINAL_VARIABLES)
            .envs(start.environment.iter().copied())
            .kill_on_drop(true);
        if let (Some(shell), Some(folder)) = (login_shell, start.prompt_marks) {
            prompt_marks::add(shell, &program, folder, start.environment, &mut command);
        }

        let slave = terminal.slave.as_raw_fd();
        unsafe {
            command.pre_exec(move || {
                if libc::login_tty(slave) != 0 {
                    return Err(io::Error::last_os_error());
                }
                close_fds::set_fds_cloexec(3, &[]);
                Ok(())
            });
        }
        kodosi_os::process::with_default_signals(command.as_std_mut());

        let child = command.spawn()?;
        let child_pid = child.id().ok_or_else(|| {
            KodosiError::Spawn("spawned shell did not report a process id".to_owned())
        })?;

        Ok((
            Self {
                master: terminal.master,
                child_pid,
                child: Some(child),
            },
            reader,
        ))
    }

    pub fn working_directory(&self) -> Option<PathBuf> {
        let pid = foreground_process_group(&self.master).unwrap_or(self.child_pid);
        process_directory(pid).or_else(|| process_directory(self.child_pid))
    }

    pub const fn child_pid(&self) -> u32 {
        self.child_pid
    }

    pub fn foreground_process_group(&self) -> Option<u32> {
        foreground_process_group(&self.master)
    }

    pub fn foreground_is_child(&self) -> bool {
        foreground_process_group(&self.master) == Some(self.child_pid)
    }

    pub fn reads_keys(&self) -> bool {
        tcgetattr(&self.master)
            .is_ok_and(|attributes| !attributes.local_modes.contains(LocalModes::ICANON))
    }

    pub fn foreground_program(&self) -> Option<String> {
        let pid = foreground_process_group(&self.master)?;
        let arguments = process_arguments(pid)?;
        program_identity(&arguments).map(str::to_owned)
    }

    pub fn foreground(&self, name: &str) -> Foreground {
        let group = self.foreground_process_group();
        let (arguments, environment) = group.and_then(process_details).unwrap_or_default();
        Foreground {
            group,
            variable: variable(&environment, name),
            arguments,
        }
    }

    pub fn resize(
        &self,
        rows: u16,
        cols: u16,
        width_pixels: Option<u16>,
        height_pixels: Option<u16>,
    ) -> Result<()> {
        set_terminal_size(&self.master, cols, rows, width_pixels, height_pixels)
    }

    pub fn request_shutdown(&mut self, stage: ShutdownStage) -> Result<()> {
        if self.child.is_none() {
            return Ok(());
        }
        let signal = match stage {
            ShutdownStage::Interrupt => return self.interrupt(),
            ShutdownStage::Hangup => Signal::SIGHUP,
            ShutdownStage::Terminate => Signal::SIGTERM,
            ShutdownStage::Force => Signal::SIGKILL,
        };
        let mut failure = Ok(());
        for process in session_processes(self.child_pid)? {
            // The number may belong to another program by now.
            if process_belongs_to_session(process, self.child_pid)
                && let Err(error) = kill(Pid::from_raw(process), signal)
                && error != Errno::ESRCH
            {
                failure = failure.and(Err(error));
            }
        }
        Ok(failure.map_err(io::Error::from)?)
    }

    /// Interrupts the program in front, or the shell when that program just ended.
    fn interrupt(&self) -> Result<()> {
        let shell = self.child_pid as i32;
        let front = foreground_process_group(&self.master).and_then(|group| group.try_into().ok());
        for group in front.into_iter().chain([shell]).filter(|group| *group > 0) {
            let group = Pid::from_raw(group);
            let inside = unistd::getsid(Some(group)) == Ok(Pid::from_raw(shell));
            if !inside || group == unistd::getpgrp() {
                continue;
            }
            match killpg(group, Signal::SIGINT) {
                Err(Errno::ESRCH) => {}
                sent => return Ok(sent.map_err(io::Error::from)?),
            }
        }
        Ok(())
    }

    pub async fn wait_within(&mut self, grace: Duration) -> Result<WaitOutcome> {
        let Some(child) = self.child.as_mut() else {
            return Ok(WaitOutcome::Reaped);
        };
        match tokio::time::timeout(grace, async {
            child.wait().await?;
            while !session_processes(self.child_pid)?.is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok(())
        })
        .await
        {
            // The numeric session ID may be reused while the last output drains.
            Ok(result) => result.map(|()| {
                self.child = None;
                WaitOutcome::Reaped
            }),
            Err(_) => Ok(WaitOutcome::TimedOut),
        }
    }
}

#[cfg(target_os = "macos")]
const NO_FREE_PTY: Errno = Errno::ENXIO;

#[cfg(not(target_os = "macos"))]
const NO_FREE_PTY: Errno = Errno::ENOSPC;

fn open_failure(error: Errno) -> KodosiError {
    if error == NO_FREE_PTY {
        KodosiError::NoFreePty
    } else {
        io::Error::from(error).into()
    }
}

impl Drop for KodosiPty {
    fn drop(&mut self) {
        drop(self.request_shutdown(ShutdownStage::Force));
    }
}

fn set_terminal_size(
    terminal: impl AsFd,
    columns: u16,
    rows: u16,
    width_in_pixels: Option<u16>,
    height_in_pixels: Option<u16>,
) -> Result<()> {
    let size = rustix::termios::Winsize {
        ws_col: columns,
        ws_row: rows,
        ws_xpixel: width_in_pixels.unwrap_or(0),
        ws_ypixel: height_in_pixels.unwrap_or(0),
    };
    Ok(tcsetwinsize(terminal, size).map_err(io::Error::from)?)
}

const LOGIN_SHELLS: [&str; 8] = ["bash", "csh", "dash", "fish", "ksh", "sh", "tcsh", "zsh"];

fn login_shell_name(program: &Path) -> Option<&str> {
    let name = program.file_name()?.to_str()?;
    LOGIN_SHELLS.contains(&name).then_some(name)
}

fn find_executable(candidate: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;

    let metadata = candidate.metadata().ok()?;
    (metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .then(|| candidate.to_path_buf())
}

fn resolve_program(program: &Path, working_dir: Option<&Path>) -> Option<PathBuf> {
    if program.is_absolute() {
        return find_executable(program);
    }
    if program.components().count() > 1 {
        return find_executable(
            &working_dir.map_or_else(|| program.to_owned(), |cwd| cwd.join(program)),
        );
    }
    let paths = env::var_os("PATH")?;
    for path in env::split_paths(&paths) {
        if let Some(resolved) = find_executable(
            &working_dir.map_or_else(|| path.join(program), |cwd| cwd.join(&path).join(program)),
        ) {
            return Some(resolved);
        }
    }
    None
}

fn foreground_process_group(terminal: impl AsFd) -> Option<u32> {
    tcgetpgrp(terminal)
        .ok()
        .and_then(|group| u32::try_from(group.as_raw_nonzero().get()).ok())
}

#[cfg(test)]
mod tests {
    use rustix::io::fcntl_getfd;

    use super::*;

    fn start(program: &str) -> Start<'_> {
        Start {
            program: Path::new(program),
            arguments: &[],
            directory: None,
            rows: 24,
            cols: 80,
            environment: &[],
            prompt_marks: None,
        }
    }

    async fn type_line(reader: &mut PtyReader, mut line: &[u8]) {
        let mut buffer = [0; 4096];
        while !line.is_empty() {
            match reader.transfer(&mut buffer, Some(line)).await.unwrap() {
                Transfer::Wrote(count) => line = &line[count..],
                Transfer::Read(count) => assert!(count > 0, "the shell ended before its input"),
            }
        }
    }

    async fn read_until(reader: &mut PtyReader, marker: &str) {
        let mut output = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !String::from_utf8_lossy(&output).contains(marker) {
            let mut bytes = [0; 4096];
            let count = tokio::time::timeout_at(deadline, reader.read(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            assert!(count > 0, "{}", String::from_utf8_lossy(&output));
            output.extend_from_slice(&bytes[..count]);
        }
    }

    async fn end_by_force(pty: &mut KodosiPty, reader: &mut PtyReader) {
        pty.request_shutdown(ShutdownStage::Force).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut buffer = [0; 4096];
        let mut readable = true;
        loop {
            tokio::select! {
                outcome = pty.wait_within(deadline.saturating_duration_since(tokio::time::Instant::now())) => {
                    assert_eq!(
                        outcome.unwrap(),
                        WaitOutcome::Reaped,
                        "a process of the terminal outlived its forced shutdown"
                    );
                    return;
                }
                read = reader.read(&mut buffer), if readable => {
                    readable = matches!(read, Ok(count) if count > 0);
                }
            }
        }
    }

    #[tokio::test]
    async fn other_programs_of_the_host_do_not_inherit_a_terminal() {
        let (mut pty, mut reader) = KodosiPty::spawn(start("/bin/cat")).unwrap();
        for descriptor in [&pty.master, reader.fd.get_ref()] {
            assert!(fcntl_getfd(descriptor).unwrap().contains(FdFlags::CLOEXEC));
        }
        end_by_force(&mut pty, &mut reader).await;
    }

    #[test]
    fn bare_shell_name_does_not_search_the_project_before_path() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let shadow = root.path().join("sh");
        std::fs::write(&shadow, "#!/bin/sh\nexit 42\n").unwrap();
        std::fs::set_permissions(&shadow, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_ne!(
            resolve_program(Path::new("sh"), Some(root.path())),
            Some(shadow)
        );
    }

    #[tokio::test]
    async fn stop_waits_for_background_job_groups_after_the_shell_exits() {
        let root = tempfile::tempdir().unwrap();
        let (mut pty, mut reader) = KodosiPty::spawn(Start {
            arguments: &["-i".to_owned()],
            directory: Some(root.path()),
            ..start("/bin/sh")
        })
        .unwrap();
        let command = b"sh -c 'trap \"\" HUP TERM; echo $$ > child; printf \"ready-%s\\n\" child; exec sleep 30' &\n";
        type_line(&mut reader, command).await;
        read_until(&mut reader, "ready-child").await;
        let child = std::fs::read_to_string(root.path().join("child"))
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        assert_ne!(
            unistd::getpgid(Some(Pid::from_raw(child)))
                .unwrap()
                .as_raw(),
            pty.child_pid as i32
        );
        pty.request_shutdown(ShutdownStage::Hangup).unwrap();
        tokio::time::timeout(Duration::from_secs(5), pty.child.as_mut().unwrap().wait())
            .await
            .unwrap()
            .unwrap();
        assert!(session_processes(pty.child_pid).unwrap().contains(&child));
        assert_eq!(
            pty.wait_within(Duration::ZERO).await.unwrap(),
            WaitOutcome::TimedOut
        );
        end_by_force(&mut pty, &mut reader).await;
        assert!(session_processes(pty.child_pid).unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_program_in_front_shows_its_arguments_variables_and_process_group() {
        const NAME: &str =
            "unix::tests::the_program_in_front_shows_its_arguments_variables_and_process_group";
        if env::var_os("KODOSI_TEST_HOME").is_some() {
            use std::io::Write as _;
            writeln!(std::io::stdout(), "PROBE-READY").unwrap();
            std::io::stdin().read_line(&mut String::new()).unwrap();
            return;
        }
        let line = format!(
            "KODOSI_TEST_HOME=/agent/home '{}' --exact {NAME} --test-threads=1 --nocapture\n",
            env::current_exe().unwrap().display()
        );
        let (mut pty, mut reader) = KodosiPty::spawn(Start {
            arguments: &["-i".to_owned()],
            ..start("/bin/sh")
        })
        .unwrap();
        type_line(&mut reader, line.as_bytes()).await;
        read_until(&mut reader, "PROBE-READY").await;
        let foreground = pty.foreground("KODOSI_TEST_HOME");
        assert_eq!(foreground.variable.as_deref(), Some("/agent/home"));
        assert_eq!(pty.foreground("KODOSI_TEST_MISSING").variable, None);
        assert_eq!(
            foreground.arguments[1..],
            ["--exact", NAME, "--test-threads=1", "--nocapture"]
        );
        let group = foreground.group.unwrap();
        assert_ne!(group, pty.child_pid);
        assert_eq!(process_group(group), Some(group));
        end_by_force(&mut pty, &mut reader).await;
    }

    #[test]
    fn a_terminal_program_ends_on_signals_its_host_blocks_and_ignores() {
        use nix::sys::signal::{SigHandler, SigSet, signal};
        const NAME: &str =
            "unix::tests::a_terminal_program_ends_on_signals_its_host_blocks_and_ignores";
        const HOST: &str = "KODOSI_TEST_HOST_BLOCKS_SIGNALS";
        if env::var_os(HOST).is_none() {
            let output = std::process::Command::new(env::current_exe().unwrap())
                .args(["--exact", NAME, "--test-threads=1"])
                .env(HOST, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        }
        let signals = [Signal::SIGHUP, Signal::SIGINT, Signal::SIGTERM];
        SigSet::from_iter(signals).thread_block().unwrap();
        for host_signal in signals {
            unsafe { signal(host_signal, SigHandler::SigIgn) }.unwrap();
        }
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for stage in [
                    ShutdownStage::Interrupt,
                    ShutdownStage::Hangup,
                    ShutdownStage::Terminate,
                ] {
                    let arguments = ["-c", "echo ready; exec sleep 30"].map(str::to_owned);
                    let (mut pty, mut reader) = KodosiPty::spawn(Start {
                        arguments: &arguments,
                        ..start("/bin/sh")
                    })
                    .unwrap();
                    let mut output = Vec::new();
                    while !String::from_utf8_lossy(&output).contains("ready") {
                        let mut bytes = [0; 256];
                        let count =
                            tokio::time::timeout(Duration::from_secs(5), reader.read(&mut bytes))
                                .await
                                .unwrap()
                                .unwrap();
                        assert!(count > 0, "{stage:?}");
                        output.extend_from_slice(&bytes[..count]);
                    }
                    pty.request_shutdown(stage).unwrap();
                    assert_eq!(
                        pty.wait_within(Duration::from_secs(5)).await.unwrap(),
                        WaitOutcome::Reaped,
                        "{stage:?}"
                    );
                }
            });
    }
}
