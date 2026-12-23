//! The terminal of a program on Windows.

use std::{
    collections::HashMap,
    ffi::{OsStr, c_void},
    io::{self, PipeReader, PipeWriter, Read as _, Write as _},
    os::windows::{
        ffi::OsStrExt as _,
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::{Mutex, PoisonError, mpsc as std_mpsc},
    time::Duration,
};

use tokio::sync::{mpsc, oneshot};
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, WAIT_OBJECT_0},
    System::{
        Console::{HPCON, SetConsoleCtrlHandler},
        JobObjects::{
            AssignProcessToJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
            QueryInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread,
            STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
            WaitForSingleObject,
        },
    },
};

use super::{Foreground, KodosiError, Result, ShutdownStage, Start, Transfer, WaitOutcome};

mod conpty;
mod processes;
mod program;

use conpty::{Console, PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES, conpty, hresult, size};
use processes::image_identity;
pub use processes::process_start;
use program::{command_line, environment_block, is_system_bash, resolve_program};

const READ_BYTES: usize = 64 * 1024;
const THREAD_STACK: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(20);
const MAX_JOB_PROCESSES: usize = 4096;
const OPAQUE_SHELLS: [&str; 2] = ["ssh", "wsl"];

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

#[derive(Debug)]
struct Write {
    bytes: Vec<u8>,
    done: Option<oneshot::Sender<io::Result<usize>>>,
}

#[derive(Debug, Default)]
struct Observed {
    identities: HashMap<u32, Option<&'static str>>,
    busy: bool,
    period: u32,
}

struct Observation {
    others: Vec<u32>,
    agent: Option<(u32, &'static str)>,
    period: u32,
}

#[derive(Debug)]
pub struct KodosiPty {
    console: Option<Console>,
    job: OwnedHandle,
    process: OwnedHandle,
    child_pid: u32,
    input: std_mpsc::Sender<Write>,
    opaque: bool,
    observed: Mutex<Observed>,
}

impl KodosiPty {
    pub const fn child_pid(&self) -> u32 {
        self.child_pid
    }

    pub fn spawn(start: Start<'_>) -> Result<(Self, PtyReader)> {
        let api = conpty()?;
        start.check_directory()?;
        let program = resolve_program(start.program, start.directory)?;
        let (application, mut line) = command_line(&program, start.arguments)?;
        let environment = environment_block(std::env::vars_os(), start.environment);
        let job = kodosi_os::process::closing_job()?;
        let (input_read, input_write) = io::pipe()?;
        let (output_read, output_write) = io::pipe()?;
        let mut handle: HPCON = 0;
        hresult(unsafe {
            (api.create)(
                size(start.rows, start.cols),
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES,
                &raw mut handle,
            )
        })?;
        let console = Console { api, handle };
        drop((input_read, output_write));
        let (process, child_pid) = create_process(
            &console,
            &job,
            &application,
            &mut line,
            &environment,
            start.directory,
        )?;
        drop(hresult(unsafe { (api.release)(console.handle) }));
        let (input, requests) = std_mpsc::channel();
        spawn_writer(input_write, requests)?;
        let output = spawn_reader(output_read)?;
        let opaque = program
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                OPAQUE_SHELLS
                    .iter()
                    .any(|shell| shell.eq_ignore_ascii_case(stem))
            })
            || is_system_bash(&program);
        Ok((
            Self {
                console: Some(console),
                job,
                process,
                child_pid,
                input: input.clone(),
                opaque,
                observed: Mutex::new(Observed::default()),
            },
            PtyReader {
                output,
                chunk: Vec::new(),
                offset: 0,
                input,
                in_flight: None,
            },
        ))
    }

    pub const fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    pub fn foreground_process_group(&self) -> Option<u32> {
        if self.opaque {
            return Some(self.child_pid);
        }
        let observation = self.observe();
        if observation.others.is_empty() {
            return Some(self.child_pid);
        }
        Some(
            observation
                .agent
                .map_or(u32::MAX - observation.period, |(pid, _)| pid),
        )
    }

    pub fn foreground_is_child(&self) -> bool {
        !self.opaque && self.observe().others.is_empty()
    }

    pub const fn reads_keys(&self) -> bool {
        false
    }

    pub fn foreground_program(&self) -> Option<String> {
        if self.opaque {
            return None;
        }
        self.observe().agent.map(|(_, name)| name.to_owned())
    }

    pub fn foreground(&self, _name: &str) -> Foreground {
        Foreground {
            group: self.foreground_process_group(),
            ..Default::default()
        }
    }

    pub fn resize(
        &self,
        rows: u16,
        cols: u16,
        _width_pixels: Option<u16>,
        _height_pixels: Option<u16>,
    ) -> Result<()> {
        self.console.as_ref().map_or(Ok(()), |console| {
            Ok(hresult(unsafe {
                (console.api.resize)(console.handle, size(rows, cols))
            })?)
        })
    }

    pub fn request_shutdown(&mut self, stage: ShutdownStage) -> Result<()> {
        match stage {
            ShutdownStage::Interrupt => {
                drop(self.input.send(Write {
                    bytes: vec![0x03],
                    done: None,
                }));
            }
            ShutdownStage::Hangup => drop(self.console.take()),
            ShutdownStage::Terminate | ShutdownStage::Force => {
                if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
                    return Err(io::Error::last_os_error().into());
                }
            }
        }
        Ok(())
    }

    async fn wait(&self) {
        while !self.exited() {
            tokio::time::sleep(POLL).await;
        }
    }

    pub async fn wait_within(&mut self, grace: Duration) -> Result<WaitOutcome> {
        Ok(tokio::time::timeout(grace, async {
            self.wait().await;
            while !self.job_processes().is_empty() {
                tokio::time::sleep(POLL).await;
            }
        })
        .await
        .map_or(WaitOutcome::TimedOut, |()| WaitOutcome::Reaped))
    }

    fn exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    fn job_processes(&self) -> Vec<u32> {
        let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
            / size_of::<usize>();
        let mut capacity = 32;
        loop {
            let mut buffer = vec![0usize; header + capacity];
            let bytes = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(u32::MAX);
            let succeeded = unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    bytes,
                    ptr::null_mut(),
                )
            } != 0;
            let more = !succeeded
                && io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA.cast_signed());
            if !succeeded && !more {
                return Vec::new();
            }
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let assigned = list.NumberOfAssignedProcesses as usize;
            let listed = (list.NumberOfProcessIdsInList as usize).min(capacity);
            if (more || assigned > listed) && capacity < MAX_JOB_PROCESSES {
                capacity = (capacity * 2).min(MAX_JOB_PROCESSES);
                continue;
            }
            return buffer[header..header + listed]
                .iter()
                .filter_map(|pid| u32::try_from(*pid).ok())
                .collect();
        }
    }

    fn observe(&self) -> Observation {
        let processes = self.job_processes();
        let others: Vec<u32> = processes
            .iter()
            .copied()
            .filter(|pid| *pid != self.child_pid)
            .collect();
        let mut observed = self.observed.lock().unwrap_or_else(PoisonError::into_inner);
        observed.identities.retain(|pid, _| processes.contains(pid));
        let root = processes
            .contains(&self.child_pid)
            .then_some(self.child_pid);
        let mut agent = None;
        for pid in root.into_iter().chain(others.iter().copied()) {
            let identity = *observed
                .identities
                .entry(pid)
                .or_insert_with(|| image_identity(pid));
            if agent.is_none() {
                agent = identity.map(|name| (pid, name));
            }
        }
        let busy = !others.is_empty();
        if busy && !observed.busy {
            observed.period = observed.period.wrapping_add(1);
        }
        observed.busy = busy;
        Observation {
            others,
            agent,
            period: observed.period,
        }
    }
}

impl Drop for KodosiPty {
    fn drop(&mut self) {
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }
}

#[derive(Debug)]
pub struct PtyReader {
    output: mpsc::Receiver<io::Result<Vec<u8>>>,
    chunk: Vec<u8>,
    offset: usize,
    input: std_mpsc::Sender<Write>,
    in_flight: Option<oneshot::Receiver<io::Result<usize>>>,
}

impl PtyReader {
    pub const fn write_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.offset < self.chunk.len() {
            return Ok(self.copy(buf));
        }
        let chunk = self.output.recv().await;
        self.receive(chunk, buf)
    }

    pub async fn transfer(
        &mut self,
        read: &mut [u8],
        write: Option<&[u8]>,
    ) -> io::Result<Transfer> {
        if self.in_flight.is_none()
            && let Some(bytes) = write.filter(|bytes| !bytes.is_empty())
        {
            let (done, completion) = oneshot::channel();
            if self
                .input
                .send(Write {
                    bytes: bytes.to_vec(),
                    done: Some(done),
                })
                .is_ok()
            {
                self.in_flight = Some(completion);
            }
        }
        if self.offset < self.chunk.len() {
            return Ok(Transfer::Read(self.copy(read)));
        }
        let in_flight = &mut self.in_flight;
        let written = async {
            match in_flight {
                Some(completion) => completion.await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            written = written => {
                self.in_flight = None;
                Ok(match written {
                    Ok(Ok(count)) => Transfer::Wrote(count),
                    Ok(Err(_)) | Err(_) => Transfer::Read(0),
                })
            }
            chunk = self.output.recv() => self.receive(chunk, read).map(Transfer::Read),
        }
    }

    fn receive(&mut self, chunk: Option<io::Result<Vec<u8>>>, buf: &mut [u8]) -> io::Result<usize> {
        match chunk {
            Some(Ok(chunk)) => {
                self.chunk = chunk;
                self.offset = 0;
                Ok(self.copy(buf))
            }
            Some(Err(error)) => Err(error),
            None => Ok(0),
        }
    }

    fn copy(&mut self, buf: &mut [u8]) -> usize {
        let count = buf.len().min(self.chunk.len() - self.offset);
        buf[..count].copy_from_slice(&self.chunk[self.offset..self.offset + count]);
        self.offset += count;
        count
    }
}

struct AttributeList(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

fn create_process(
    console: &Console,
    job: &OwnedHandle,
    application: &Path,
    line: &mut [u16],
    environment: &[u16],
    directory: Option<&Path>,
) -> Result<(OwnedHandle, u32)> {
    let mut bytes = 0;
    unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut bytes) };
    let mut storage = vec![0u64; bytes.div_ceil(8)];
    let list: LPPROC_THREAD_ATTRIBUTE_LIST = storage.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut bytes) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let list = AttributeList(list);
    if unsafe {
        UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console.handle as *const c_void,
            size_of::<HPCON>(),
            ptr::null_mut(),
            ptr::null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = list.0;
    let mut information = PROCESS_INFORMATION::default();
    let application = wide(application.as_os_str());
    let directory = directory.map(|directory| wide(directory.as_os_str()));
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
        return Err(KodosiError::Spawn(format!(
            "could not start the program: {}",
            io::Error::last_os_error()
        )));
    }
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.hProcess),
            OwnedHandle::from_raw_handle(information.hThread),
        )
    };
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0
        || unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX
    {
        let error = io::Error::last_os_error();
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(KodosiError::Spawn(format!(
            "could not start the program: {error}"
        )));
    }
    drop(thread);
    Ok((process, information.dwProcessId))
}

fn spawn_writer(mut pipe: PipeWriter, requests: std_mpsc::Receiver<Write>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("kodosi-pty-input".to_owned())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            for request in requests {
                let result = pipe.write_all(&request.bytes).map(|()| request.bytes.len());
                let failed = result.is_err();
                if let Some(done) = request.done {
                    drop(done.send(result));
                }
                if failed {
                    break;
                }
            }
        })?;
    Ok(())
}

fn spawn_reader(mut pipe: PipeReader) -> io::Result<mpsc::Receiver<io::Result<Vec<u8>>>> {
    let (sender, receiver) = mpsc::channel(8);
    std::thread::Builder::new()
        .name("kodosi-pty-output".to_owned())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let mut buffer = vec![0u8; READ_BYTES];
            loop {
                let item = pipe.read(&mut buffer).map(|count| buffer[..count].to_vec());
                let last = !matches!(&item, Ok(bytes) if !bytes.is_empty());
                if sender.blocking_send(item).is_err() || last {
                    break;
                }
            }
        })?;
    Ok(receiver)
}
