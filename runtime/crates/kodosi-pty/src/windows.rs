//! The terminal of a program on Windows.

use std::{
    ffi::OsStr,
    io,
    os::windows::{
        ffi::OsStrExt as _,
        io::{AsRawHandle as _, OwnedHandle},
    },
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

use super::{Foreground, Known, Result, ShutdownStage, Start, WaitOutcome};

mod conpty;
mod create;
mod job;
mod processes;
mod program;
mod reader;

use conpty::Console;
use create::create_process;
use job::{Job, Programs, Running};
pub use processes::{open_files, process_group, process_start};
use program::{command_line, environment_block, hides_its_programs, resolve_program};
use reader::Input;
pub use reader::PtyReader;

const POLL: Duration = Duration::from_millis(20);

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

#[derive(Debug)]
pub struct KodosiPty {
    console: Option<Console>,
    job: Job,
    process: OwnedHandle,
    child_pid: u32,
    input: Input,
    opaque: bool,
    programs: Mutex<Programs>,
    known: Known,
}

impl KodosiPty {
    pub const fn child_pid(&self) -> u32 {
        self.child_pid
    }

    pub fn spawn(start: Start<'_>) -> Result<(Self, PtyReader)> {
        start.check_directory()?;
        let program = resolve_program(start.program, start.directory)?;
        let (application, mut line) = command_line(&program, start.arguments)?;
        let environment = environment_block(std::env::vars_os(), start.environment);
        let job = Job::new()?;
        let (input_read, input_write) = io::pipe()?;
        let (output_read, output_write) = io::pipe()?;
        let console = Console::open(start.rows, start.cols, &input_read, &output_write)?;
        drop((input_read, output_write));
        let (process, child_pid) = create_process(
            &console,
            &job,
            &application,
            &mut line,
            &environment,
            start.directory,
        )?;
        console.release();
        let input = Input::new(input_write)?;
        let reader = PtyReader::new(output_read, input.clone())?;
        let pty = Self {
            console: Some(console),
            job,
            process,
            child_pid,
            input,
            opaque: hides_its_programs(&program),
            programs: Mutex::default(),
            known: start.known,
        };
        Ok((pty, reader))
    }

    pub const fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    /// Windows has no process groups. A number stands for who is in front: the first program while it
    /// is alone, a known one, or one of its own for each time that other programs come.
    pub fn foreground_process_group(&self) -> Option<u32> {
        if self.opaque {
            return Some(self.child_pid);
        }
        let running = self.running();
        let Some(times) = running.others else {
            return Some(self.child_pid);
        };
        Some(running.known.map_or(u32::MAX - times, |(pid, _)| pid))
    }

    pub fn foreground_is_child(&self) -> bool {
        !self.opaque && self.running().others.is_none()
    }

    pub const fn reads_keys(&self) -> bool {
        false
    }

    /// The known program in front.
    pub fn foreground_program(&self) -> Option<&'static str> {
        if self.opaque {
            return None;
        }
        self.running().known.map(|(_, name)| name)
    }

    pub fn foreground(&self, _name: &str) -> Foreground {
        Foreground {
            group: self.foreground_process_group(),
            ..Default::default()
        }
    }

    fn running(&self) -> Running {
        let mut programs = self.programs.lock().unwrap_or_else(PoisonError::into_inner);
        programs.look(self.child_pid, &self.job.processes(), self.known)
    }

    pub fn resize(
        &self,
        rows: u16,
        cols: u16,
        _width_pixels: Option<u16>,
        _height_pixels: Option<u16>,
    ) -> Result<()> {
        match &self.console {
            Some(console) => Ok(console.resize(rows, cols)?),
            None => Ok(()),
        }
    }

    pub fn request_shutdown(&mut self, stage: ShutdownStage) -> Result<()> {
        match stage {
            ShutdownStage::Interrupt => self.input.interrupt(),
            ShutdownStage::Hangup => drop(self.console.take()),
            ShutdownStage::Terminate | ShutdownStage::Force => self.job.end()?,
        }
        Ok(())
    }

    pub async fn wait_within(&mut self, grace: Duration) -> Result<WaitOutcome> {
        let ended = tokio::time::timeout(grace, async {
            while !self.exited() || !self.job.processes().is_empty() {
                tokio::time::sleep(POLL).await;
            }
        });
        Ok(ended
            .await
            .map_or(WaitOutcome::TimedOut, |()| WaitOutcome::Reaped))
    }

    fn exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for KodosiPty {
    fn drop(&mut self) {
        drop(self.job.end());
    }
}
