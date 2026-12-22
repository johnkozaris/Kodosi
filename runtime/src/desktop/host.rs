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

use super::DesktopReply as Reply;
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

use super::{
    DesktopActivity as Activity, DesktopComputer, DesktopIntent as Intent, DesktopMarker as Marker,
    DesktopPhase as Phase, DesktopState as State, DesktopTool as Tool, DesktopWindow,
};
use crate::{
    canvas::{CanvasAnswer, PipeEnds, pipe, screen::ScreenHost},
    local_host,
    network::BackendClient,
    protocol::check::{self, Checked as _},
    text::Text,
};

mod control;
mod live;
mod picture;
mod remote;
mod run;
mod targets;
mod viewer;

use control::HANDOFF_FRESH;
pub(crate) use remote::{Listener, WindowLink};
use run::{Target, WindowRun, geometry};
pub(crate) use viewer::Viewer;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Caller {
    Local(Identity),
    Peer,
    Takeover,
}

enum Writer<'a> {
    Agent(Caller),
    Live(&'a Viewer, u64),
}

impl Caller {
    fn live(self) -> bool {
        match self {
            Self::Local(program) => program.live(),
            Self::Peer | Self::Takeover => true,
        }
    }
}

const REQUESTS: usize = 4096;
const CALL: Duration = Duration::from_secs(10);

fn window_caption(source: &Source) -> String {
    let app = source.app.trim();
    let title = source.title.trim();
    let caption = if title.is_empty() {
        app.to_owned()
    } else if app.is_empty() || title == app || title.starts_with(&format!("{app} ")) {
        title.to_owned()
    } else {
        format!("{app} - {title}")
    };
    caption
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect()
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
    transitions: AsyncMutex<()>,
    worker: AsyncMutex<Option<Client<Stream>>>,
    network: OnceLock<BackendClient>,
    computers: Mutex<Vec<DesktopComputer>>,
    keys: RandomState,
}

#[derive(Clone)]
pub(crate) struct Session {
    host: Desktop,
    channel: Arc<Channel>,
}

struct Channel {
    origin: Option<remote::Origin>,
    live: live::DecisionsContext,
    closed: AtomicBool,
    shared: watch::Sender<bool>,
    revision: watch::Sender<Option<u64>>,
    next_revision: AtomicU64,
    ended: Mutex<Option<&'static str>>,
}

impl Channel {
    fn changed(&self) {
        let revision = self.next_revision.fetch_add(1, Ordering::Relaxed);
        self.revision.send_replace(Some(revision));
    }
}

impl Desktop {
    pub(crate) fn busy(&self) -> bool {
        lock(&self.0.run).is_some()
    }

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

    pub(crate) fn session(&self) -> Session {
        self.channel(None)
    }

    fn channel(&self, origin: Option<remote::Origin>) -> Session {
        Session {
            host: self.clone(),
            channel: Arc::new(Channel {
                origin,
                live: live::DecisionsContext::default(),
                closed: AtomicBool::new(false),
                shared: watch::channel(false).0,
                revision: watch::channel(None).0,
                next_revision: AtomicU64::new(1),
                ended: Mutex::new(None),
            }),
        }
    }

    pub(crate) fn revoke(&self) -> Option<CancellationToken> {
        let channel = lock(&self.0.run).as_ref().map(|r| Arc::clone(&r.channel))?;
        Session {
            host: self.clone(),
            channel,
        }
        .stop(None, "refused")
    }

    async fn drain(&self) -> bool {
        match self.0.worker.lock().await.take() {
            Some(client) => client.stop().await,
            None => true,
        }
    }
}

impl Session {
    pub(crate) fn subscribe(&self) -> watch::Receiver<Option<u64>> {
        self.channel.revision.subscribe()
    }

    fn same(&self, run: &WindowRun) -> bool {
        Arc::ptr_eq(&run.channel, &self.channel)
    }

    fn shared(&self) -> bool {
        *self.channel.shared.borrow()
    }
    pub(crate) fn sharing(&self) -> watch::Receiver<bool> {
        self.channel.shared.subscribe()
    }
    fn closed(&self) -> bool {
        self.channel.closed.load(Ordering::Acquire)
    }
    fn watchable(&self) -> bool {
        self.host.0.screen.can_watch()
    }

    pub(crate) fn set_shared(&self, shared: bool) {
        if self
            .channel
            .shared
            .send_if_modified(|value| std::mem::replace(value, shared) != shared)
            && shared
        {
            self.channel.live.clear();
            self.stop(None, "refused");
        }
    }

    pub(crate) fn close(&self) {
        self.channel.closed.store(true, Ordering::Release);
        self.stop(None, "refused");
    }

    fn state(&self, viewer: &Viewer) -> State {
        let held = lock(&self.host.0.run);
        self.visible(held.as_ref(), viewer)
    }

    fn visible(&self, held: Option<&WindowRun>, viewer: &Viewer) -> State {
        let watchable = self.watchable();
        let mut state = match held {
            Some(run) if self.same(run) => {
                if let Some(route) = &run.route {
                    return route.visible(viewer, run);
                }
                let mut state = run.state.clone();
                state.revision = *self.channel.revision.borrow();
                state.mine = run.owner.as_ref().is_some_and(|owner| owner.same(viewer));
                if matches!(viewer, Viewer::Local) || watchable {
                    state.input_generation = run.input_generation(viewer);
                    state.can_resume = run.program != Caller::Takeover
                        && Viewer::may_change(
                            state.phase,
                            run.owner.as_ref(),
                            Phase::Agent,
                            Some(viewer),
                        );
                }
                if cfg!(target_os = "macos") && matches!(viewer, Viewer::Local) {
                    state.local_window = run.target.as_ref().map(|t| t.binding.target.id);
                }
                if !matches!(viewer, Viewer::Local) {
                    state.marker = None;
                }
                state
            }
            Some(_) => State {
                result: Some("busy".into()),
                ..State::default()
            },
            None => State {
                result: lock(&self.channel.ended).map(str::to_owned),
                ..State::default()
            },
        };
        state.watchable = watchable;
        state
    }

    async fn native_owner(&self, viewer: Viewer, intent: Intent) -> CanvasAnswer {
        let remote = matches!(viewer, Viewer::Remote { .. });
        let answer = if self.closed() || !viewer.live() || !intent.is_valid() {
            Err("refused")
        } else if remote
            && !self.watchable()
            && !matches!(intent, Intent::State {} | Intent::Stop { .. })
        {
            Err("sharing_off")
        } else {
            match intent {
                Intent::State {} => Ok(()),
                Intent::LiveReady {} | Intent::LiveChoose { .. } | Intent::LiveWindow { .. } => {
                    Err("refused")
                }
                Intent::LiveStart { run, generation } => {
                    self.change(&run, generation, Phase::Live, Some(viewer.clone()))
                        .await
                }
                Intent::LiveRead {
                    run,
                    generation,
                    words,
                    previous,
                } => {
                    match self
                        .live_read(
                            &viewer,
                            &run,
                            generation,
                            words.as_deref(),
                            previous.as_ref(),
                        )
                        .await
                    {
                        Ok(state) => return CanvasAnswer::Desktop { state },
                        Err(code) => Err(code),
                    }
                }
                Intent::LiveAct {
                    run,
                    generation,
                    reference,
                } => self.live_act(&viewer, &run, generation, reference).await,
                Intent::Stop { run } => {
                    if let Some(stopped) = self.stop(Some(&run), "stopped") {
                        stopped.cancelled().await;
                    }
                    Ok(())
                }
                Intent::Resume { run, generation } => {
                    self.change(&run, generation, Phase::Agent, Some(viewer.clone()))
                        .await
                }
            }
        };
        let mut state = if viewer.live() {
            self.state(&viewer)
        } else {
            State::default()
        };
        if let Err(code) = answer {
            state.result = Some(code.to_owned());
        }
        CanvasAnswer::Desktop { state }
    }

    pub(crate) async fn tool(&self, program: Identity, request: &str, tool: Tool) -> CanvasAnswer {
        let result = match self.use_tool(Caller::Local(program), request, tool).await {
            Ok(value) => value,
            Err(code) => Reply::Failed {
                code: code.into(),
                message: None,
            },
        };
        CanvasAnswer::DesktopTool { result }
    }

    async fn execute(
        &self,
        writer: Writer<'_>,
        request: &str,
        expected: &str,
        op: Operation,
    ) -> Result<Reply, &'static str> {
        let activity = match &op {
            Operation::Inspect { .. } => Activity::Inspect,
            Operation::Wait { .. } => Activity::Wait,
            Operation::Act { change, .. } => match change {
                Action::Point { .. } => Activity::Point,
                Action::Click { .. } => Activity::Click,
                Action::Set { .. } => Activity::Set,
                Action::Press { .. } => Activity::Press,
                Action::Type { .. } => Activity::Type,
                Action::Scroll { .. } => Activity::Scroll,
            },
            Operation::ClickAt { .. } => Activity::Click,
            Operation::Drag { .. } => Activity::Drag,
            Operation::Stop {} => return Err("refused"),
        };
        let mutating = !matches!(
            activity,
            Activity::Inspect | Activity::Wait | Activity::Point
        );
        let deadline = match op {
            Operation::Wait { seconds, .. } => CALL + Duration::from_secs(u64::from(seconds)),
            _ => CALL,
        };
        let (id, cancel, source, point) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| self.same(r) && r.id == expected)
                .ok_or("refused")?;
            if self.closed() || self.shared() {
                return Err("refused");
            }
            if run.cancellation.is_cancelled() {
                return Err("paused");
            }
            match writer {
                Writer::Agent(program) => {
                    if run.state.phase != Phase::Agent {
                        return Err("paused");
                    }
                    if run.program != program || !program.live() {
                        return Err("refused");
                    }
                }
                Writer::Live(viewer, generation) => {
                    if !run.live_owner(viewer, generation) {
                        return Err("paused");
                    }
                }
            }
            if run.expired() || run.ledger.len() >= REQUESTS {
                let id = run.id.clone();
                drop(held);
                self.stop(Some(&id), "refused");
                return Err("refused");
            }
            if run.inflight {
                return Err("busy");
            }
            let source = run
                .target
                .as_ref()
                .and_then(Target::source)
                .ok_or("target_gone")?;
            if matches!(writer, Writer::Live(..)) {
                run.check_live_operation(&op, &source)?;
            }
            let mut marker = run.marker(&op, &source, activity)?;
            if !run.ledger.insert(request.to_owned()) {
                return Err("outcome_unknown");
            }
            if let Some((at, observation)) = run.handoff.take()
                && matches!(
                    op,
                    Operation::Inspect {
                        find: None,
                        image: false
                    }
                )
                && at.elapsed() <= HANDOFF_FRESH
                && run.geometry == Some(geometry(&source))
            {
                return Ok(Reply::Observed { observation });
            }
            let point = if activity == Activity::Point {
                Some(marker.take().ok_or("unsupported")?)
            } else {
                None
            };
            run.inflight = true;
            run.state.activity = Some(activity);
            run.state.marker = marker;
            run.state.result = None;
            run.changed();
            (run.id.clone(), run.cancellation.clone(), source, point)
        };
        let work = async {
            if point.is_some() && matches!(writer, Writer::Live(..)) {
                return Ok(Outcome::Checked);
            }
            let mut client = self.host.0.worker.lock().await;
            let client = client.as_mut().ok_or(Failure::OutcomeUnknown)?;
            if cancel.is_cancelled() {
                return Err(Failure::Refused);
            }
            if point.is_some() {
                client.check().await.map(|()| Outcome::Checked)
            } else {
                client.call(op).await
            }
        };
        let abandoned = DropGuard::new((), |()| {
            if !cancel.is_cancelled() {
                self.stop(Some(&id), "outcome_unknown");
            }
        });
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(if mutating {"outcome_unknown"} else {"paused"}),
            result = timeout(deadline,work) => result.unwrap_or(Err(Failure::OutcomeUnknown)),
        };
        DropGuard::dismiss(abandoned);
        let mut held = lock(&self.host.0.run);
        let Some(run) = held
            .as_mut()
            .filter(|r| r.id == id && !cancel.is_cancelled())
        else {
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "paused"
            });
        };
        run.inflight = false;
        if matches!(writer, Writer::Live(..))
            && run.state.result.as_deref() == Some("interrupted")
            && !matches!(answer, Err(_) | Ok(Outcome::Failed { .. }))
        {
            return Err("interrupted");
        }
        let Some(current) = run
            .target
            .as_ref()
            .and_then(Target::source)
            .filter(|_| !run.expired())
        else {
            drop(held);
            self.stop(Some(&id), "target_gone");
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "target_gone"
            });
        };
        let marker = run.state.marker.take();
        let same_geometry = geometry(&current) == geometry(&source);
        let result = match answer {
            Ok(Outcome::Checked) if point.is_some() => {
                if !same_geometry || run.geometry != Some(geometry(&source)) {
                    run.invalidate();
                    return Err("stale_view");
                }
                run.state.marker = point;
                run.state.result = Some("pointed".into());
                Reply::Status {
                    state: "pointed".into(),
                    result: None,
                }
            }
            Ok(Outcome::Observed { observation }) => {
                if !same_geometry {
                    run.invalidate();
                    return Err("stale_view");
                }
                run.remember(&observation, &current);
                run.state.result = Some("observed".into());
                Reply::Observed { observation }
            }
            Ok(Outcome::Applied {
                effect,
                observation,
            }) => {
                run.clear_view();
                if let Some(after) = &observation {
                    run.remember(after, &current);
                }
                let verified = matches!(effect, Effect::Verified | Effect::Unchanged);
                if same_geometry {
                    run.state.marker = marker.map(|mut m| {
                        m.verified = verified;
                        m
                    });
                }
                let status = match effect {
                    Effect::Verified => "verified",
                    Effect::Unchanged => "unchanged",
                    Effect::NotObserved => "not_observed",
                    Effect::Sent => "sent",
                };
                run.state.result = Some(status.into());
                let delivery = if !mutating || effect == Effect::Unchanged {
                    "none"
                } else {
                    "sent"
                };
                Reply::Applied {
                    delivery: delivery.into(),
                    effect,
                    observation,
                }
            }
            Ok(Outcome::Failed { code }) | Err(code) => {
                let failure = match code {
                    Failure::Busy => "busy",
                    Failure::UserBusy => "user_busy",
                    Failure::StaleView => "stale_view",
                    Failure::Refused => "refused",
                    Failure::TargetGone => "target_gone",
                    Failure::Unsupported => "unsupported",
                    Failure::OutcomeUnknown => "outcome_unknown",
                };
                if code == Failure::UserBusy {
                    run.state.activity = None;
                } else {
                    run.clear_view();
                }
                run.state.result = Some(failure.into());
                run.changed();
                drop(held);
                if matches!(code, Failure::TargetGone | Failure::OutcomeUnknown) {
                    self.stop(Some(&id), failure);
                }
                return Err(failure);
            }
            _ => {
                drop(held);
                self.stop(Some(&id), "outcome_unknown");
                return Err("outcome_unknown");
            }
        };
        run.active = Instant::now();
        run.changed();
        Ok(result)
    }
}
