//! The terminal of a program on Unix.

use std::{
    io,
    os::fd::{AsFd, AsRawFd, OwnedFd},
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use nix::{
    errno::Errno,
    pty::{OpenptyResult, openpty},
    sys::signal::{Signal, kill, killpg},
    unistd::{self, Pid},
};
use rustix::{
    io::{FdFlags, fcntl_setfd},
    termios::{LocalModes, tcgetattr, tcgetpgrp, tcsetwinsize},
};
use tokio::process::Child;

use super::{Foreground, Known, KodosiError, Result, ShutdownStage, Start, WaitOutcome};

mod processes;
mod program;
mod reader;
#[cfg(test)]
mod tests;

pub use processes::{open_files, process_group, process_session, process_start};
use processes::{
    process_arguments, process_belongs_to_session, process_details, process_directory,
    session_processes, variable,
};
pub use reader::PtyReader;

#[derive(Debug)]
pub struct KodosiPty {
    master: OwnedFd,
    child_pid: u32,
    child: Option<Child>,
    known: Known,
}

impl KodosiPty {
    pub fn spawn(start: Start<'_>) -> Result<(Self, PtyReader)> {
        start.check_directory()?;
        let mut command = program::command(&start)?;
        let terminal = open_terminal(start.rows, start.cols)?;
        let reader = PtyReader::new(terminal.master.try_clone()?)?;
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
                known: start.known,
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

    /// The known program in front.
    pub fn foreground_program(&self) -> Option<&'static str> {
        let pid = foreground_process_group(&self.master)?;
        (self.known)(&process_arguments(pid)?)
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

fn open_terminal(rows: u16, cols: u16) -> Result<OpenptyResult> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let terminal = {
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        openpty(None, None).map_err(open_failure)?
    };
    set_terminal_size(&terminal.master, cols, rows, None, None)?;
    for descriptor in [&terminal.master, &terminal.slave] {
        fcntl_setfd(descriptor, FdFlags::CLOEXEC).map_err(io::Error::from)?;
    }
    Ok(terminal)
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

fn foreground_process_group(terminal: impl AsFd) -> Option<u32> {
    tcgetpgrp(terminal)
        .ok()
        .and_then(|group| u32::try_from(group.as_raw_nonzero().get()).ok())
}
