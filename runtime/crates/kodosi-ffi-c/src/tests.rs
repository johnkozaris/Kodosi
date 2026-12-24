#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use super::{callbacks::Gate, subscriptions::SubscriptionState};
use bytes::Bytes;
use std::ffi::CString;
use tokio_util::sync::CancellationToken;

pub(super) const NO_CALLBACKS: KodosiCallbacks = KodosiCallbacks {
    on_event: None,
    on_terminal_data: None,
    on_terminal_control: None,
    on_terminal_connect_result: None,
    on_terminal_checkpoint: None,
    on_video_frame: None,
    on_video_message: None,
    on_video_stale: None,
    on_video_sound: None,
    on_video_detail: None,
};

pub(super) fn state<T>(callbacks: KodosiCallbacks, userdata: &T) -> State {
    State::new(
        callbacks,
        UserData(ptr::from_ref(userdata).cast_mut().cast()),
    )
}

fn subscription(session: Uuid, generation: u64) -> Arc<SubscriptionState> {
    let session = session.to_string();
    let view = SubscriptionState::new(&session, "view", generation, CancellationToken::new());
    Arc::new(view.unwrap())
}

#[test]
fn opaque_unknown_and_stopped_handles_are_not_dereferenced() {
    for handle in [ptr::null_mut(), usize::MAX as *mut c_void] {
        assert!(instance::known(handle).is_none());
        unsafe { kodosi_stop(handle) };
    }
}

#[test]
fn failure_words_stay_inside_the_callers_buffer() {
    let mut small = [c_char::from_ne_bytes([0x7f]); 8];
    let mut words =
        |code, capacity| unsafe { kodosi_failure_words(code, small.as_mut_ptr(), capacity) };
    assert_eq!(words(KODOSI_FFI_BUSY, 4), 1);
    assert_eq!(words(KODOSI_FFI_DESER_FAILED, 8), 0);
    assert_eq!(small[3], 0);
    assert!(small[4..].iter().all(|byte| byte.to_ne_bytes() == [0x7f]));
}

#[test]
fn start_rejects_missing_or_wrong_callback_table() {
    let (none, size) = (NO_CALLBACKS, std::mem::size_of::<KodosiCallbacks>());
    for (callbacks, size) in [(ptr::null(), 0), (&raw const none, size)] {
        assert!(unsafe { kodosi_start(callbacks, size, ptr::null_mut()) }.is_null());
    }
}

#[test]
fn callback_shutdown_waits_for_inflight_borrowed_userdata() {
    let gate = Arc::new(Gate::default());
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let callback_gate = Arc::clone(&gate);
    let callback_barrier = Arc::clone(&barrier);
    let worker = std::thread::spawn(move || {
        let _permit = callback_gate.enter().unwrap();
        callback_barrier.wait();
        callback_barrier.wait();
    });
    barrier.wait();
    gate.close();
    assert!(!gate.is_done());
    assert!(gate.enter().is_none());
    barrier.wait();
    gate.wait();
    assert!(gate.is_done());
    worker.join().unwrap();
}

#[test]
fn old_subscription_completion_cannot_remove_a_replacement() {
    let state = state(NO_CALLBACKS, &());
    let session = Uuid::now_v7();
    let old = subscription(session, 1);
    let current = subscription(session, 2);
    lock(&state.subscriptions)
        .entries
        .insert(session, Arc::clone(&current));
    state.ended(session, &old);
    assert!(Arc::ptr_eq(
        lock(&state.subscriptions).entries.get(&session).unwrap(),
        &current
    ));
}

#[test]
fn callbacks_can_retire_their_own_subscription_without_deadlock() {
    let state = state(NO_CALLBACKS, &());
    let token = subscription(Uuid::now_v7(), 1);
    assert!(state.callback(Some(&token), || token.retire()).is_some());
    assert!(state.callback(Some(&token), || ()).is_none());
    token.gate.wait();
}

#[test]
fn a_callback_of_one_gate_does_not_excuse_waiting_for_another() {
    let runtime = Gate::default();
    let activation = Gate::default();
    {
        let _scope = CallbackScope::enter(&activation);
        assert!(CallbackScope::within(&activation));
        assert!(!CallbackScope::within(&runtime));
        let _nested = CallbackScope::enter(&runtime);
        assert!(CallbackScope::within(&runtime));
    }
    assert!(!CallbackScope::within(&activation));
    assert!(!CallbackScope::within(&runtime));
}

struct HeldCalls {
    entered: std::sync::mpsc::Sender<()>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
    count: AtomicUsize,
}
unsafe extern "C" fn held_frame(
    _: *const c_char,
    _: *const KodosiVideoFrame,
    userdata: *mut c_void,
) -> i32 {
    let calls = unsafe { &*userdata.cast::<HeldCalls>() };
    calls.count.fetch_add(1, Ordering::SeqCst);
    let _ = calls.entered.send(());
    let _ = lock(&calls.release).recv();
    KODOSI_VIDEO_TAKEN
}
#[test]
fn no_video_call_runs_once_the_app_ended_its_watch() {
    use kodosi_runtime::video::{Codec, Encoded, Frame, FrameKind, Shown, Took};
    let executor = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (entered, calls_entered) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel();
    let calls = HeldCalls {
        entered,
        release: Mutex::new(released),
        count: AtomicUsize::new(0),
    };
    let callbacks = KodosiCallbacks {
        on_video_frame: Some(held_frame),
        ..NO_CALLBACKS
    };
    let state = Arc::new(state(callbacks, &calls));
    let watch = Arc::new(video::Watch::new(
        CString::new(Uuid::now_v7().to_string()).unwrap(),
        CancellationToken::new(),
    ));
    let (shown, watched) = tokio::sync::mpsc::channel(4);
    let (took, mut answers) = tokio::sync::mpsc::channel(4);
    let serving = executor.spawn(video::serve(
        Arc::clone(&state),
        Arc::clone(&watch),
        watched,
        took,
    ));
    let picture = Encoded {
        codec: Codec::H264,
        kind: FrameKind::Key,
        size: [320, 200],
        mark: None,
        region: None,
        detail: None,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
    };
    let frame = Frame { id: 1, picture }.encode();
    shown.blocking_send(Shown::Frame(frame.clone())).unwrap();
    calls_entered.recv().unwrap();
    // A second frame is already queued while the first callback borrows the decoder.
    shown.blocking_send(Shown::Frame(frame)).unwrap();
    let ending = {
        let watch = Arc::clone(&watch);
        std::thread::spawn(move || watch.end())
    };
    executor.block_on(watch.cancel.cancelled());
    assert!(!watch.gate.is_done());
    assert!(watch.gate.enter().is_none());
    assert!(
        !ending.is_finished(),
        "the watch ends only once the app's call returned, so the app may free its decoder then"
    );
    release.send(()).unwrap();
    ending.join().unwrap();
    assert_eq!(answers.blocking_recv(), Some(Took::Taken));
    drop(shown);
    executor.block_on(serving).unwrap();
    assert_eq!(
        calls.count.load(Ordering::SeqCst),
        1,
        "no call after the end"
    );
    drop(state);
    executor.shutdown_timeout(Duration::from_secs(1));
}
