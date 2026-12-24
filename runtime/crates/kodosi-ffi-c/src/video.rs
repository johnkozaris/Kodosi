use std::{
    ffi::{CString, c_char, c_void},
    ptr,
    sync::{Arc, Mutex},
};

use kodosi_runtime::video::{Frame, FrameKind, Shown, Took};
use stream::detail::{Change, Display};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::{
    KODOSI_DETAIL_CLEAR, KODOSI_DETAIL_EXACT, KODOSI_DETAIL_RESET, KODOSI_FFI_BUSY,
    KODOSI_FFI_DESER_FAILED, KODOSI_FFI_RUNTIME_STOPPED, KODOSI_FFI_SESSION_NOT_FOUND,
    KODOSI_VIDEO_ANCHOR, KODOSI_VIDEO_DELTA, KODOSI_VIDEO_FAILED, KODOSI_VIDEO_KEY,
    KodosiVideoDetail, KodosiVideoFrame, KodosiVideoPlace, KodosiVideoRegion,
    callbacks::{CallbackScope, Gate, State, lock},
    instance::{named_id, with_instance},
};

const MOST_WATCHES: usize = 32;
const THREAD_QUEUE: usize = 1;

pub(super) struct Watch {
    pub(super) pipe: CString,
    pub(super) gate: Gate,
    pub(super) cancel: CancellationToken,
    took: Mutex<Option<mpsc::Sender<Took>>>,
}

impl Watch {
    pub(super) fn new(pipe: CString, cancel: CancellationToken) -> Self {
        Self {
            pipe,
            gate: Gate::default(),
            cancel,
            took: Mutex::new(None),
        }
    }

    pub(super) fn end(&self) {
        self.retire();
        if !CallbackScope::within(&self.gate) {
            self.gate.wait();
        }
    }

    pub(super) fn retire(&self) {
        self.gate.close();
        self.cancel.cancel();
        lock(&self.took).take();
    }
}

pub(super) async fn serve(
    state: Arc<State>,
    watch: Arc<Watch>,
    mut shown: mpsc::Receiver<Shown>,
    took: mpsc::Sender<Took>,
) {
    *lock(&watch.took) = Some(took.clone());
    let (items, mut inbox) = mpsc::channel(THREAD_QUEUE);
    let (called, finished) = oneshot::channel::<()>();
    let thread = {
        let watch = Arc::clone(&watch);
        std::thread::Builder::new()
            .name("kodosi-video".into())
            .spawn(move || {
                call(&state, &watch, &mut inbox, &took);
                drop(called);
            })
    };
    if let Err(error) = thread {
        tracing::warn!(%error, "a video could not get its thread");
        return;
    }
    loop {
        let next = tokio::select! {
            biased;
            () = watch.cancel.cancelled() => break,
            next = shown.recv() => next,
        };
        let Some(next) = next else { break };
        if items.send(next).await.is_err() {
            break;
        }
    }
    drop(items);
    drop(finished.await);
}

fn call(
    state: &State,
    watch: &Watch,
    inbox: &mut mpsc::Receiver<Shown>,
    took: &mpsc::Sender<Took>,
) {
    let mut playback = stream::sound::Playback::default();
    while let Some(next) = inbox.blocking_recv() {
        let answer = match next {
            Shown::Sound(message) => {
                let Some(callback) = state.callbacks.on_video_sound else {
                    continue;
                };
                state
                    .video_call(watch, || {
                        playback.push(&message, |stream, pcm| unsafe {
                            callback(
                                watch.pipe.as_ptr(),
                                stream,
                                pcm.as_ptr(),
                                pcm.len(),
                                state.userdata.get(),
                            );
                        });
                    })
                    .map(|()| None)
            }
            Shown::Message(message) => state
                .video_message(watch, message.get(1..).unwrap_or_default())
                .map(|()| None),
            Shown::Stale(flag) => state.video_stale(watch, flag).map(|()| None),
            Shown::Detail(message) => state
                .video_call(watch, || state.video_detail(watch, &message))
                .map(|()| None),
            Shown::Frame(message) => state.video_frame(watch, &message).map(Some),
        };
        match answer {
            None => return,
            Some(Some(answer)) => {
                if took.blocking_send(answer).is_err() {
                    return;
                }
            }
            Some(None) => {}
        }
    }
}

impl From<[u16; 4]> for KodosiVideoPlace {
    fn from([x, y, width, height]: [u16; 4]) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl State {
    fn video_call<R>(&self, watch: &Watch, action: impl FnOnce() -> R) -> Option<R> {
        let _permit = self.gate.enter()?;
        let _watch = watch.gate.enter()?;
        let _scope = CallbackScope::enter(&self.gate);
        let _own = CallbackScope::enter(&watch.gate);
        Some(action())
    }

    fn video_detail(&self, watch: &Watch, update: &[u8]) {
        let (Some(callback), Some(Display { size, change })) =
            (self.callbacks.on_video_detail, Display::read(update))
        else {
            return;
        };
        let nowhere = KodosiVideoPlace::default();
        let (kind, area, places, png) = match change {
            Change::Exact { area, parts, png } => (KODOSI_DETAIL_EXACT, area.into(), parts, png),
            Change::Clear(places) => (KODOSI_DETAIL_CLEAR, nowhere, places, &[][..]),
            Change::Reset => (KODOSI_DETAIL_RESET, nowhere, Vec::new(), &[][..]),
        };
        let places: Vec<KodosiVideoPlace> = places.into_iter().map(Into::into).collect();
        let [width, height] = size;
        let detail = KodosiVideoDetail {
            kind,
            width,
            height,
            area,
            places: places.as_ptr(),
            place_count: places.len(),
            png: png.as_ptr(),
            length: png.len(),
        };
        unsafe { callback(watch.pipe.as_ptr(), &raw const detail, self.userdata.get()) };
    }

    fn video_frame(&self, watch: &Watch, message: &bytes::Bytes) -> Option<Took> {
        let Some(Frame { picture, .. }) = Frame::decode(message) else {
            return Some(Took::Failed);
        };
        let callback = self.callbacks.on_video_frame?;
        let region = picture.region.map(|region| KodosiVideoRegion {
            x: region.x as f32,
            y: region.y as f32,
            width: region.width as f32,
            height: region.height as f32,
        });
        let [width, height] = picture.size;
        let frame = KodosiVideoFrame {
            codec: picture.codec.wire(),
            kind: match picture.kind {
                FrameKind::Delta => KODOSI_VIDEO_DELTA,
                FrameKind::Key => KODOSI_VIDEO_KEY,
                FrameKind::Anchor => KODOSI_VIDEO_ANCHOR,
            },
            width,
            height,
            region: region.as_ref().map_or(ptr::null(), ptr::from_ref),
            data: picture.data.as_ptr(),
            length: picture.data.len(),
        };
        let result = self.video_call(watch, || unsafe {
            if let Some(update) = &picture.detail {
                self.video_detail(watch, update.bytes());
            }
            callback(watch.pipe.as_ptr(), &raw const frame, self.userdata.get())
        })?;
        Some(if result == KODOSI_VIDEO_FAILED {
            Took::Failed
        } else {
            Took::Taken
        })
    }

    fn video_message(&self, watch: &Watch, json: &[u8]) -> Option<()> {
        let callback = self.callbacks.on_video_message?;
        self.video_call(watch, || unsafe {
            callback(
                watch.pipe.as_ptr(),
                json.as_ptr(),
                json.len(),
                self.userdata.get(),
            );
        })
    }

    fn video_stale(&self, watch: &Watch, stale: bool) -> Option<()> {
        let callback = self.callbacks.on_video_stale?;
        self.video_call(watch, || unsafe {
            callback(watch.pipe.as_ptr(), stale, self.userdata.get());
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_video_watch(handle: *mut c_void, pipe: *const c_char) -> i32 {
    with_instance(handle, |instance| {
        let state = &instance.state;
        let (id, name) = unsafe { named_id(pipe) }?;
        let name = CString::new(name).map_err(|_| KODOSI_FFI_DESER_FAILED)?;
        let watch = Arc::new(Watch::new(name, state.cancel.child_token()));
        let prior = {
            let mut watches = lock(&state.watches);
            if state.cancel.is_cancelled() {
                return Err(KODOSI_FFI_RUNTIME_STOPPED);
            }
            watches.retain(|_, watch| !watch.gate.is_done());
            if !watches.contains_key(&id) && watches.len() >= MOST_WATCHES {
                return Err(KODOSI_FFI_BUSY);
            }
            watches.insert(id, Arc::clone(&watch))
        };
        if let Some(prior) = prior {
            prior.end();
        }
        let watching = instance.link.watch_video(instance, id, Arc::clone(&watch));
        if watching.is_err() {
            watch.retire();
        }
        watching
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_video_restart(handle: *mut c_void, pipe: *const c_char) -> i32 {
    with_instance(handle, |instance| {
        let (id, _) = unsafe { named_id(pipe) }?;
        let watch = lock(&instance.state.watches).get(&id).cloned();
        let took = lock(&watch.ok_or(KODOSI_FFI_SESSION_NOT_FOUND)?.took).clone();
        match took.map(|took| took.try_send(Took::Restart)) {
            Some(Err(mpsc::error::TrySendError::Closed(_))) => Err(KODOSI_FFI_SESSION_NOT_FOUND),
            _ => Ok(()),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_video_unwatch(handle: *mut c_void, pipe: *const c_char) -> i32 {
    with_instance(handle, |instance| {
        let (id, _) = unsafe { named_id(pipe) }?;
        let watch = lock(&instance.state.watches).remove(&id);
        watch.ok_or(KODOSI_FFI_SESSION_NOT_FOUND)?.end();
        Ok(())
    })
}
