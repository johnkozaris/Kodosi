//! The runtime of this process, from its start until its thread ended, and how the calls of the app reach it.

use std::{
    ffi::{CStr, c_char, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use kodosi_runtime::{Error, diagnostics, text};
use tokio::{runtime::Runtime as Executor, task::JoinSet};
use uuid::Uuid;

use super::{
    KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED, KODOSI_FFI_NULL_HANDLE, KODOSI_FFI_OK,
    KODOSI_FFI_PANIC, KODOSI_FFI_PAYLOAD_TOO_LARGE, KODOSI_FFI_RUNTIME_STOPPED,
    KODOSI_FFI_SESSION_NOT_FOUND, KODOSI_FFI_STALE_SUBSCRIPTION,
    KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED, KODOSI_MAX_FRAME_BYTES, KODOSI_START_ALREADY_ACTIVE,
    KODOSI_START_FAILED, KODOSI_START_INVALID_CALLBACKS, KodosiCallbacks, STOP_BUDGET, Started,
    callbacks::{self, State, UserData, lock},
    here,
    link::{self, Link, Runner},
    start_error, start_failure, starting,
};

/// There is one runtime at a time. Each start gets another handle, so an old one reaches nothing.
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
static NEXT_HANDLE: AtomicUsize = AtomicUsize::new(1);

enum Active {
    Starting,
    Running(usize, Arc<Instance>),
}

/// The place of the one runtime. It is free again however the start or the run ends.
struct Place;

impl Place {
    fn take() -> Option<Self> {
        let mut active = lock(&ACTIVE);
        if active.is_some() {
            return None;
        }
        *active = Some(Active::Starting);
        Some(Self)
    }

    fn give(&self, instance: &Arc<Instance>) -> usize {
        let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        *lock(&ACTIVE) = Some(Active::Running(handle, Arc::clone(instance)));
        handle
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *lock(&ACTIVE) = None;
    }
}

#[derive(Default)]
pub(super) struct Completion {
    done: Mutex<bool>,
    changed: Condvar,
}

impl Completion {
    fn finish(&self) {
        *lock(&self.done) = true;
        self.changed.notify_all();
    }

    pub(super) fn wait(&self) {
        let done = self
            .changed
            .wait_while(lock(&self.done), |done| !*done)
            .unwrap_or_else(PoisonError::into_inner);
        drop(done);
    }
}

pub(super) struct Instance {
    pub(super) link: Link,
    pub(super) state: Arc<State>,
    pub(super) executor: tokio::runtime::Handle,
    tasks: Mutex<Option<JoinSet<()>>>,
    pub(super) stopped: Completion,
}

impl Instance {
    pub(super) fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) -> Done {
        let mut tasks = lock(&self.tasks);
        let tasks = tasks
            .as_mut()
            .filter(|_| !self.state.cancel.is_cancelled())
            .ok_or(KODOSI_FFI_RUNTIME_STOPPED)?;
        while tasks.try_join_next().is_some() {}
        tasks.spawn_on(future, &self.executor);
        Ok(())
    }
}

/// The runtime behind a handle, also while it stops.
pub(super) fn known(handle: *mut c_void) -> Option<Arc<Instance>> {
    match &*lock(&ACTIVE) {
        Some(Active::Running(key, instance)) if *key == handle as usize => {
            Some(Arc::clone(instance))
        }
        _ => None,
    }
}

/// The runtime of this process as long as nobody stopped it.
#[cfg(feature = "host")]
pub(super) fn running() -> Option<Arc<Instance>> {
    match &*lock(&ACTIVE) {
        Some(Active::Running(_, instance)) if !instance.state.cancel.is_cancelled() => {
            Some(Arc::clone(instance))
        }
        _ => None,
    }
}

/// What a call of the app comes to: nothing went wrong, or the code of what did.
pub(super) type Done = Result<(), i32>;

/// No panic goes through to the app.
pub(super) fn caught<T>(panicked: T, call: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or(panicked)
}

pub(super) fn done(call: impl FnOnce() -> Done) -> i32 {
    caught(KODOSI_FFI_PANIC, || call().err().unwrap_or(KODOSI_FFI_OK))
}

pub(super) fn with_instance(handle: *mut c_void, call: impl FnOnce(&Arc<Instance>) -> Done) -> i32 {
    done(|| {
        let instance = known(handle)
            .filter(|instance| !instance.state.cancel.is_cancelled())
            .ok_or(KODOSI_FFI_NULL_HANDLE)?;
        call(&instance)
    })
}

/// Runs a call that answers with bytes and gives their length, also when `out` is too small
/// to take them. A failure is its negative code.
pub(super) unsafe fn answered(
    out: *mut u8,
    capacity: usize,
    answer: impl FnOnce() -> Result<Vec<u8>, i32>,
) -> i64 {
    caught(i64::from(KODOSI_FFI_PANIC), || match answer() {
        Ok(bytes) => {
            if bytes.len() <= capacity && !out.is_null() {
                unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
            }
            i64::try_from(bytes.len()).unwrap_or(i64::MAX)
        }
        Err(code) => -i64::from(code),
    })
}

pub(super) unsafe fn name<'a>(value: *const c_char) -> Result<&'a str, i32> {
    if value.is_null() {
        return Err(KODOSI_FFI_DESER_FAILED);
    }
    let value = unsafe { CStr::from_ptr(value) }.to_str().ok();
    value
        .filter(|value| value.len() <= 256)
        .ok_or(KODOSI_FFI_DESER_FAILED)
}

// Parse the identity once, retaining the caller's spelling for callbacks.
pub(super) unsafe fn named_id<'a>(value: *const c_char) -> Result<(Uuid, &'a str), i32> {
    let name = unsafe { name(value) }?;
    let id = Uuid::parse_str(name).map_err(|_| KODOSI_FFI_DESER_FAILED)?;
    Ok((id, name))
}

pub(super) unsafe fn payload<'a>(bytes: *const u8, len: usize) -> Result<&'a [u8], i32> {
    if len > KODOSI_MAX_FRAME_BYTES {
        return Err(KODOSI_FFI_PAYLOAD_TOO_LARGE);
    }
    match (bytes.is_null(), len) {
        (false, _) => Ok(unsafe { std::slice::from_raw_parts(bytes, len) }),
        (true, 0) => Ok(&[]),
        (true, _) => Err(KODOSI_FFI_DESER_FAILED),
    }
}

pub(super) fn code(error: &Error) -> i32 {
    match error {
        Error::Busy => KODOSI_FFI_BUSY,
        Error::Stopped => KODOSI_FFI_RUNTIME_STOPPED,
        Error::NotFound => KODOSI_FFI_SESSION_NOT_FOUND,
        Error::Stale => KODOSI_FFI_STALE_SUBSCRIPTION,
        _ => KODOSI_FFI_DESER_FAILED,
    }
}

/// What a person reads about a code. The apps have no words of their own for one.
pub(super) fn code_words(code: i32) -> text::Text {
    match code {
        KODOSI_FFI_BUSY => Error::Busy.text(),
        KODOSI_FFI_RUNTIME_STOPPED => Error::Stopped.text(),
        KODOSI_FFI_SESSION_NOT_FOUND => Error::NotFound.text(),
        KODOSI_FFI_STALE_SUBSCRIPTION => Error::Stale.text(),
        KODOSI_FFI_PAYLOAD_TOO_LARGE => text!("This message is too large to send."),
        KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED => text!("This session fell behind. Try again."),
        _ => text!("That did not work."),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_start(
    callbacks: *const KodosiCallbacks,
    callbacks_size: usize,
    userdata: *mut c_void,
) -> *mut c_void {
    starting(ptr::null_mut(), || {
        if callbacks.is_null() || callbacks_size != std::mem::size_of::<KodosiCallbacks>() {
            return Err(start_failure(
                KODOSI_START_INVALID_CALLBACKS,
                "The runtime callbacks are missing or sized for another ABI.",
            ));
        }
        let callbacks = unsafe { callbacks.read() };
        if callbacks.on_event.is_none()
            || callbacks.on_terminal_data.is_none()
            || callbacks.on_terminal_control.is_none()
            || callbacks.on_terminal_connect_result.is_none()
            || callbacks.on_terminal_checkpoint.is_none()
            || callbacks.on_video_frame.is_none()
            || callbacks.on_video_message.is_none()
            || callbacks.on_video_stale.is_none()
        {
            return Err(start_failure(
                KODOSI_START_INVALID_CALLBACKS,
                "A required runtime callback is missing.",
            ));
        }
        let place = Place::take().ok_or_else(|| {
            start_failure(
                KODOSI_START_ALREADY_ACTIVE,
                "This process already runs the Kodosi runtime.",
            )
        })?;
        let (ready, opened) = std::sync::mpsc::sync_channel(1);
        let userdata = UserData(userdata);
        std::thread::Builder::new()
            .name("kodosi-runtime".into())
            .spawn(move || run(callbacks, userdata, place, &ready))
            .map_err(start_error)?;
        let (handle, instance, runner) = opened.recv().map_err(|_| {
            start_failure(
                KODOSI_START_FAILED,
                "The runtime thread ended before reporting.",
            )
        })??;
        let _ = runner.spawn(&instance);
        Ok(handle as *mut c_void)
    })
}

type Opened = (usize, Arc<Instance>, Runner);

fn open(
    callbacks: KodosiCallbacks,
    userdata: UserData,
) -> Started<(Executor, Arc<Instance>, Runner)> {
    let config = here::start_config()?;
    diagnostics::install(&config.data_root, diagnostics::Role::App);
    let executor = here::executor().map_err(start_error)?;
    let (link, runner) = executor.block_on(Link::open(&config)).map_err(|error| {
        tracing::error!(%error, "could not start the runtime for the app");
        start_error(error)
    })?;
    let instance = Arc::new(Instance {
        link,
        state: Arc::new(State::new(callbacks, userdata)),
        executor: executor.handle().clone(),
        tasks: Mutex::new(Some(JoinSet::new())),
        stopped: Completion::default(),
    });
    Ok((executor, instance, runner))
}

fn run(
    callbacks: KodosiCallbacks,
    userdata: UserData,
    place: Place,
    ready: &std::sync::mpsc::SyncSender<Started<Opened>>,
) {
    let (executor, instance, runner) = match open(callbacks, userdata) {
        Ok(opened) => opened,
        Err(failure) => {
            drop(place);
            let _ = ready.send(Err(failure));
            return;
        }
    };
    let opened = (place.give(&instance), Arc::clone(&instance), runner);
    if ready.send(Ok(opened)).is_err() {
        instance.state.close();
    }
    let state = &instance.state;
    let served = catch_unwind(AssertUnwindSafe(|| {
        executor.block_on(state.cancel.run_until_cancelled(instance.link.stopped()));
        state.close();
        executor.block_on(async {
            let _ = tokio::time::timeout(STOP_BUDGET, instance.link.shutdown()).await;
        });
        state.gate.wait();
        let tasks = lock(&instance.tasks).take();
        if let Some(mut tasks) = tasks {
            executor.block_on(tasks.shutdown());
        }
    }));
    if served.is_err() {
        tracing::error!("the runtime of the app panicked");
    }
    state.gate.close();
    state.gate.wait();
    executor.shutdown_timeout(STOP_BUDGET);
    drop(place);
    instance.stopped.finish();
}
