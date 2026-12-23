//! The windows of this computer that agents use, one at a time, under the eyes of their owner.

use std::{
    collections::{HashMap, HashSet, hash_map::RandomState},
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use super::{
    DesktopActivity as Activity, DesktopCode as Code, DesktopComputer, DesktopIntent as Intent,
    DesktopMarker as Marker, DesktopPhase as Phase, DesktopReply as Reply, DesktopState as State,
    DesktopTool as Tool, DesktopWindow, LiveControl,
};
use ::desktop::{
    Action, Client, Effect, Failure, Observation, Open, Operation, Outcome, Rect, VERSION, Window,
};
use kodosi_os::{ipc::Stream, process::Identity};
use screen::{Binding, Listing, link::Window as Source};
use tokio::{
    sync::{Mutex as AsyncMutex, watch},
    time::{Instant, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    agents::decisions::Decisions,
    canvas::{CanvasAnswer, PipeEnds, pipe, screen::ScreenHost},
    local_host,
    network::BackendClient,
    protocol::check::{self, Checked as _},
    text::Text,
};

mod control;
mod guest;
mod live;
mod operate;
mod picture;
mod route;
mod run;
mod targets;
mod tools;
mod viewer;
mod words;

use guest::Origin;
pub(crate) use guest::{Listener, WindowLink};
use operate::Writer;
use route::Route;
use run::{Geometry, Grant, WindowRun};
pub(crate) use viewer::Viewer;

const CALL: Duration = Duration::from_secs(10);

/// Who uses a window: a program of this computer, the owner by hand, or a session on another computer of the owner.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Caller {
    Local(Identity),
    Peer,
    Takeover,
}

impl Caller {
    fn live(self) -> bool {
        match self {
            Self::Local(program) => program.live(),
            Self::Peer | Self::Takeover => true,
        }
    }
}

impl Reply {
    const fn failed(code: Code) -> Self {
        Self::Failed {
            code,
            message: None,
        }
    }
}

impl From<Failure> for Code {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Busy => Self::Busy,
            Failure::UserBusy => Self::UserBusy,
            Failure::StaleView => Self::StaleView,
            Failure::Refused => Self::Refused,
            Failure::TargetGone => Self::TargetGone,
            Failure::Unsupported => Self::Unsupported,
            Failure::OutcomeUnknown => Self::OutcomeUnknown,
        }
    }
}

impl From<Effect> for Code {
    fn from(effect: Effect) -> Self {
        match effect {
            Effect::Verified => Self::Verified,
            Effect::Unchanged => Self::Unchanged,
            Effect::NotObserved => Self::NotObserved,
            Effect::Sent => Self::Sent,
        }
    }
}

fn short(text: &str) -> bool {
    check::words(text, "text", super::MOST_WORDS).is_ok()
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone)]
pub(crate) struct Desktop(Arc<Host>);

struct Host {
    root: PathBuf,
    screen: ScreenHost,
    run: Mutex<Option<WindowRun>>,
    /// The control changes hands once at a time, and the helper goes with it.
    transitions: AsyncMutex<()>,
    worker: AsyncMutex<Option<Client<Stream>>>,
    network: OnceLock<BackendClient>,
    computers: Mutex<Vec<DesktopComputer>>,
    keys: RandomState,
}

/// The way of one session, or of one session on another computer, to the windows.
#[derive(Clone)]
pub(crate) struct Session {
    host: Desktop,
    channel: Arc<Channel>,
}

struct Channel {
    origin: Option<Origin>,
    decisions: Mutex<Option<Arc<Decisions>>>,
    closed: AtomicBool,
    shared: watch::Sender<bool>,
    revision: watch::Sender<Option<u64>>,
    next_revision: AtomicU64,
    /// Why this session has no window any more.
    ended: Mutex<Option<Code>>,
}

impl Channel {
    fn changed(&self) {
        let revision = self.next_revision.fetch_add(1, Ordering::Relaxed);
        self.revision.send_replace(Some(revision));
    }
}

impl Desktop {
    pub(crate) fn new(root: &Path, screen: ScreenHost) -> Self {
        Self(Arc::new(Host {
            root: root.to_owned(),
            screen,
            run: Mutex::new(None),
            transitions: AsyncMutex::new(()),
            worker: AsyncMutex::new(None),
            network: OnceLock::new(),
            computers: Mutex::default(),
            keys: RandomState::new(),
        }))
    }

    pub(crate) fn busy(&self) -> bool {
        lock(&self.0.run).is_some()
    }

    pub(crate) fn session(&self) -> Session {
        self.channel(None)
    }

    fn channel(&self, origin: Option<Origin>) -> Session {
        Session {
            host: self.clone(),
            channel: Arc::new(Channel {
                origin,
                decisions: Mutex::default(),
                closed: AtomicBool::new(false),
                shared: watch::channel(false).0,
                revision: watch::channel(None).0,
                next_revision: AtomicU64::new(1),
                ended: Mutex::default(),
            }),
        }
    }

    pub(crate) fn revoke(&self) -> Option<CancellationToken> {
        self.held(|_| true, |run| run.end(Code::Refused))
    }

    /// Works on the window in use if it is the one that `which` means. Whoever looks at it hears of what
    /// changed, and it ends when the work says so.
    fn held<R>(
        &self,
        which: impl FnOnce(&WindowRun) -> bool,
        work: impl FnOnce(&mut WindowRun) -> R,
    ) -> Option<R> {
        let mut held = lock(&self.0.run);
        let run = held.as_mut().filter(|run| which(run))?;
        let (before, ended) = (run.state.clone(), run.ends.is_some());
        let result = work(run);
        if run.ends.is_some() && !ended {
            self.finish(run);
        }
        if run.state != before {
            run.channel.changed();
        }
        Some(result)
    }
}

impl Session {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Option<u64>> {
        self.channel.revision.subscribe()
    }

    pub(crate) fn sharing(&self) -> watch::Receiver<bool> {
        self.channel.shared.subscribe()
    }

    /// Only a private session that is still open uses windows.
    fn open(&self) -> bool {
        !self.channel.closed.load(Ordering::Acquire) && !*self.channel.shared.borrow()
    }

    fn watchable(&self) -> bool {
        self.host.0.screen.can_watch()
    }

    pub(crate) fn set_shared(&self, shared: bool) {
        let changes = |value: &mut bool| std::mem::replace(value, shared) != shared;
        if self.channel.shared.send_if_modified(changes) && shared {
            self.stop(|_| true, Code::Refused);
        }
    }

    pub(crate) fn close(&self) {
        self.channel.closed.store(true, Ordering::Release);
        self.stop(|_| true, Code::Refused);
    }

    fn uses(&self, run: &WindowRun) -> bool {
        Arc::ptr_eq(&run.channel, &self.channel)
    }

    fn held<R>(
        &self,
        which: impl FnOnce(&WindowRun) -> bool,
        work: impl FnOnce(&mut WindowRun) -> R,
    ) -> Option<R> {
        self.host.held(|run| self.uses(run) && which(run), work)
    }

    /// Works on the window as long as the control has not changed hands.
    fn during<R>(&self, grant: &Grant, work: impl FnOnce(&mut WindowRun) -> R) -> Option<R> {
        self.held(|run| run.is(&grant.run, grant.generation), work)
    }

    /// Ends the window. What comes back is cancelled when nobody controls it any more.
    fn stop(
        &self,
        which: impl FnOnce(&WindowRun) -> bool,
        reason: Code,
    ) -> Option<CancellationToken> {
        self.held(which, |run| run.end(reason))
    }

    /// Ends the window when the work for its present control is given up on the way.
    fn guard(&self, grant: &Grant, reason: Code) -> DropGuard<(), impl FnOnce(()) + use<>> {
        let (session, grant) = (self.clone(), grant.clone());
        DropGuard::new((), move |()| {
            session.during(&grant, |run| run.end(reason));
        })
    }

    fn state(&self, viewer: &Viewer) -> State {
        self.visible(lock(&self.host.0.run).as_ref(), viewer)
    }

    fn visible(&self, held: Option<&WindowRun>, viewer: &Viewer) -> State {
        let watchable = self.watchable();
        let result = match held {
            Some(run) if self.uses(run) => return run.visible(viewer, watchable),
            Some(_) => Some(Code::Busy),
            None => *lock(&self.channel.ended),
        };
        State {
            result,
            watchable,
            ..State::default()
        }
    }

    /// What the owner asks from a device, for a window here or on another computer.
    pub(crate) async fn owner(&self, viewer: Viewer, intent: Intent) -> CanvasAnswer {
        let reads = matches!(intent, Intent::LiveRead { .. });
        let answer = if self.open() && viewer.live() && intent.is_valid() {
            self.asked(&viewer, intent).await
        } else {
            Err(Code::Refused)
        };
        let state = if self.open() && viewer.live() {
            let state = answer.unwrap_or_else(|code| State {
                result: Some(code),
                ..self.state(&viewer)
            });
            if reads {
                self.offer(&viewer, &state);
            }
            state
        } else {
            State::default()
        };
        CanvasAnswer::Desktop { state }
    }

    async fn asked(&self, viewer: &Viewer, intent: Intent) -> Result<State, Code> {
        if let Intent::LiveRead {
            run, generation, ..
        }
        | Intent::LiveAct {
            run, generation, ..
        } = &intent
        {
            // The owner goes on, so what was offered for the words before is not meant any more.
            let offered =
                |held: &mut WindowRun| held.offered.take_if(|offered| offered.viewer.same(viewer));
            self.held(|held| held.is(run, *generation), offered);
        }
        match intent {
            Intent::State {} => return Ok(self.state(viewer)),
            Intent::LiveReady {} => return Ok(self.decides(viewer).await),
            Intent::LiveChoose {
                run,
                generation,
                basis,
            } => return self.live_choose(viewer, &run, generation, &basis).await,
            Intent::LiveWindow { pid, window } => {
                if !matches!(viewer, Viewer::Local) || cfg!(not(target_os = "macos")) {
                    return Err(Code::Refused);
                }
                self.open_live(pid, window).await?;
                return Ok(self.state(viewer));
            }
            _ => {}
        }
        let Some(route) = self.route() else {
            return self.act(viewer, intent).await;
        };
        let mut state = route.owner(viewer, intent).await?;
        if state.run.is_some() {
            let active = self.state(viewer);
            if active.run != state.run || active.generation > state.generation {
                return Err(Code::StaleView);
            }
            state.revision = active.revision;
        }
        Ok(state)
    }

    /// What the owner does with a window of this computer.
    async fn act(&self, viewer: &Viewer, intent: Intent) -> Result<State, Code> {
        let far = matches!(viewer, Viewer::Remote { .. });
        let harmless = matches!(intent, Intent::State {} | Intent::Stop { .. });
        if far && !harmless && !self.watchable() {
            return Err(Code::SharingOff);
        }
        let change = async |run: &str, generation, next| {
            self.change(run, generation, next, Some(viewer.clone()))
                .await
        };
        match intent {
            Intent::State {} => {}
            Intent::LiveStart { run, generation } => {
                change(&run, generation, Phase::Live).await?;
            }
            Intent::Resume { run, generation } => {
                change(&run, generation, Phase::Agent).await?;
            }
            Intent::LiveRead {
                run,
                generation,
                words,
                previous,
            } => {
                let words = words.as_deref();
                return self
                    .live_read(viewer, &run, generation, words, previous.as_ref())
                    .await;
            }
            Intent::LiveAct {
                run,
                generation,
                reference,
            } => {
                self.live_act(viewer, &run, generation, &reference).await?;
            }
            Intent::Stop { run } => {
                if let Some(stopped) = self.stop(|held| held.id == run, Code::Stopped) {
                    stopped.cancelled().await;
                }
            }
            Intent::LiveReady {} | Intent::LiveChoose { .. } | Intent::LiveWindow { .. } => {
                return Err(Code::Refused);
            }
        }
        Ok(self.state(viewer))
    }

    /// What an agent does with a window. The program must come from this session.
    pub(crate) async fn tool(&self, program: Identity, request: &str, tool: Tool) -> CanvasAnswer {
        let program = Caller::Local(program);
        let result = self.use_tool(program, request, tool).await;
        CanvasAnswer::DesktopTool {
            result: result.unwrap_or_else(Reply::failed),
        }
    }
}
