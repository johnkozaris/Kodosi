use std::{
    mem::DropGuard,
    sync::{MutexGuard, PoisonError},
};

use tokio::{runtime::Handle, sync::watch};

use super::{channel::Transport, *};
use crate::{
    network::{Moment, TerminalStatus},
    protocol::Presence,
};

const SEND: Duration = Duration::from_secs(10);
const PRESENCE_REFRESH: Duration = Duration::from_secs(crate::protocol::PRESENCE_REFRESH_SECONDS);
const WAITING_FRAMES: usize = 256;
pub(super) const PIPE_ID: usize = 16;
const SILENCE: Duration = Duration::from_secs(45);
const LINK_WAIT: Duration = Duration::from_secs(10);
const WAKE_CHECK: Duration = Duration::from_secs(2);
const WAKE_ANSWER: Duration = Duration::from_secs(5);
const UNANSWERED: Duration = Duration::from_secs(2);

#[cfg_attr(
    feature = "phone",
    expect(
        dead_code,
        reason = "only a host registers sessions on the device link"
    )
)]
pub(crate) enum HostEvent {
    Refused(Error),
    AccessChanged,
    Viewer(Visitor),
}

/// Another device that opened a pipe to this one, as the server names it.
#[cfg_attr(
    feature = "phone",
    expect(dead_code, reason = "only a computer lets another device in")
)]
pub(crate) struct Visitor {
    pub(super) pipe: Pipe,
    pub(super) user: String,
    pub(super) device: String,
}

#[derive(PartialEq, Eq)]
enum PipeKind {
    View,
    Call,
}

struct Route {
    kind: PipeKind,
    incoming: channel::Delivery,
}

#[cfg_attr(
    feature = "phone",
    expect(
        dead_code,
        reason = "only a host registers sessions on the device link"
    )
)]
struct Hosting {
    registration: Uuid,
    incarnation: Uuid,
    events: mpsc::Sender<HostEvent>,
    announced: bool,
    status: Option<TerminalStatus>,
}

#[derive(Clone)]
struct Outgoing {
    runtime: Handle,
    control: mpsc::UnboundedSender<Message>,
    frames: mpsc::Sender<Message>,
}

#[derive(Default)]
struct Shared {
    routes: BTreeMap<Uuid, Route>,
    hosting: BTreeMap<Uuid, Hosting>,
    presence: Presence,
    /// The server names a caller only to a computer that answers calls.
    callers: Option<mpsc::Sender<Visitor>>,
}

/// Whether the server hears this device.
#[derive(Default)]
pub(crate) struct Line {
    outgoing: Option<Outgoing>,
    connects: u64,
    wanted: usize,
    /// Since when somebody wants the connection and it is down.
    down_since: Option<tokio::time::Instant>,
}

/// Whoever holds it wants the connection.
pub(crate) struct Wanted<'a>(&'a Link);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Full,
    /// Somebody waits for the connection.
    Needed,
    /// The app asked for it, or the computer slept.
    Anew,
}

/// The one connection of this device to the server. Whoever needs both locks takes `shared` first.
#[derive(Default)]
pub(crate) struct Link {
    shared: std::sync::Mutex<Shared>,
    line: watch::Sender<Line>,
    background: watch::Sender<bool>,
    needed: Notify,
    asked: Notify,
    probed: Notify,
}

#[cfg(feature = "host")]
pub(crate) struct Hosted {
    link: Arc<Link>,
    session: Uuid,
    registration: Uuid,
    pub(super) events: mpsc::Receiver<HostEvent>,
}

#[cfg(feature = "host")]
impl Hosted {
    pub(super) fn share(&self, status: Option<TerminalStatus>) {
        let mut shared = self.link.shared();
        let hosting = shared.hosting.get_mut(&self.session);
        let Some(hosting) = hosting.filter(|kept| kept.registration == self.registration) else {
            return;
        };
        if hosting.announced {
            let run = hosting.incarnation;
            self.link
                .tell(&status_message(self.session, run, status.as_ref()));
        }
        hosting.status = status;
    }
}

#[cfg(feature = "host")]
impl Drop for Hosted {
    fn drop(&mut self) {
        let mut shared = self.link.shared();
        let hosting = shared.hosting.get(&self.session);
        if hosting.is_some_and(|hosting| hosting.registration == self.registration) {
            shared.hosting.remove(&self.session);
            self.link
                .tell(&json!({"type":"unhost","sessionId":self.session}));
        }
    }
}

pub(crate) struct Pipe {
    id: Uuid,
    link: Arc<Link>,
    outgoing: Outgoing,
    incoming: channel::Inbox,
}

impl Pipe {
    pub(super) const fn id(&self) -> Uuid {
        self.id
    }
}

impl Transport for Pipe {
    fn send<'a>(
        &self,
        bytes: &'a mut Option<Vec<u8>>,
    ) -> impl Future<Output = Result<()>> + Send + use<'a> {
        let frames = self.outgoing.frames.clone();
        let id = self.id;
        async move {
            let permit = tokio::time::timeout(SEND, frames.reserve())
                .await
                .map_err(|_| Error::Closed)?
                .map_err(|_| Error::Closed)?;
            if let Some(payload) = bytes.take() {
                let mut frame = Vec::with_capacity(PIPE_ID + payload.len());
                frame.extend_from_slice(id.as_bytes());
                frame.extend_from_slice(&payload);
                permit.send(Message::binary(frame));
            }
            Ok(())
        }
    }

    async fn receive(&mut self) -> Result<Option<Bytes>> {
        self.incoming.receive().await
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let open = self.link.shared().routes.remove(&self.id);
        if open.is_some() {
            // Close follows this pipe’s final frames, even when a client thread drops it.
            let close = text(&json!({"type":"close","pipe":self.id}));
            if let Err(mpsc::error::TrySendError::Full(close)) =
                self.outgoing.frames.try_send(close)
            {
                let frames = self.outgoing.frames.clone();
                self.outgoing.runtime.spawn(async move {
                    let _sent = tokio::time::timeout(SEND, frames.send(close)).await;
                });
            }
        }
    }
}

fn text(value: &Value) -> Message {
    Message::text(value.to_string())
}

fn status_message(session: Uuid, run: Uuid, status: Option<&TerminalStatus>) -> Value {
    json!({"type":"status","sessionId":session,"incarnationId":run,"status":status})
}

fn presence_message(presence: Presence) -> Value {
    json!({"type":"presence","state":presence})
}

impl Drop for Wanted<'_> {
    fn drop(&mut self) {
        self.0.line.send_modify(|line| {
            line.wanted -= 1;
            line.down_since.take_if(|_| line.wanted == 0);
        });
    }
}

impl Link {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(feature = "host")]
    pub(crate) fn host(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Hosted {
        let (events, received) = mpsc::channel(128);
        let registration = Uuid::now_v7();
        let hosting = Hosting {
            registration,
            incarnation,
            events,
            announced: false,
            status: None,
        };
        self.shared().hosting.insert(session, hosting);
        self.announce();
        Hosted {
            link: Arc::clone(self),
            session,
            registration,
            events: received,
        }
    }

    pub(crate) async fn open(self: &Arc<Self>, session: Uuid, incarnation: Uuid) -> Result<Pipe> {
        self.until_connected().await;
        self.request(
            PipeKind::View,
            |id| json!({"type":"open","pipe":id,"sessionId":session,"incarnationId":incarnation}),
        )
    }

    fn outgoing(&self) -> Option<Outgoing> {
        self.line.borrow().outgoing.clone()
    }

    /// Tells the server, if it hears this device.
    fn tell(&self, message: &Value) {
        if let Some(outgoing) = &self.line.borrow().outgoing {
            drop(outgoing.control.send(text(message)));
        }
    }

    pub(super) fn relay(&self, pipe: Uuid) {
        self.tell(&json!({"type":"relay","pipe":pipe}));
    }

    pub(crate) async fn call(self: &Arc<Self>, device: &str) -> Result<Pipe> {
        self.until_connected().await;
        self.request(
            PipeKind::Call,
            |id| json!({"type":"call","pipe":id,"deviceId":device}),
        )
    }

    async fn until_connected(&self) {
        let mut line = self.line.subscribe();
        if line.borrow().outgoing.is_none() {
            self.needed.notify_one();
            let connected = line.wait_for(|line| line.outgoing.is_some());
            drop(tokio::time::timeout(LINK_WAIT, connected).await);
        }
    }

    pub(crate) async fn wait_to_reconnect(&self, delay: Duration, hurry: bool) -> Wait {
        let started = Moment::now();
        let mut check = tokio::time::interval(WAKE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let full = tokio::time::sleep(delay);
        tokio::pin!(full);
        loop {
            tokio::select! {
                () = &mut full => return Wait::Full,
                () = self.asked.notified() => return Wait::Anew,
                () = self.needed.notified(), if hurry => return Wait::Needed,
                _ = check.tick() => {
                    if started.slept_until(Moment::now()) {
                        return Wait::Anew;
                    }
                }
            }
        }
    }

    pub(crate) fn retry_now(&self) {
        self.asked.notify_one();
    }

    pub(crate) fn probe(&self) {
        self.probed.notify_one();
    }

    pub(crate) fn set_background(&self, background: bool) {
        self.background
            .send_if_modified(|kept| std::mem::replace(kept, background) != background);
    }

    pub(crate) fn in_background(&self) -> bool {
        *self.background.borrow()
    }

    pub(crate) async fn until_background(&self, background: bool) {
        drop(
            self.background
                .subscribe()
                .wait_for(|kept| *kept == background)
                .await,
        );
    }

    pub(crate) async fn until_down(&self) {
        let mut line = self.line.subscribe();
        drop(line.wait_for(|line| line.outgoing.is_none()).await);
    }

    pub(crate) fn present(&self, presence: Presence) {
        let presence = match presence {
            Presence::Idle => Presence::Away,
            presence => presence,
        };
        let mut shared = self.shared();
        if std::mem::replace(&mut shared.presence, presence) != presence {
            self.tell(&presence_message(presence));
        }
    }

    fn refresh_presence(&self) {
        let shared = self.shared();
        if shared.presence != Presence::Away {
            self.tell(&presence_message(shared.presence));
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn take_calls(&self, callers: mpsc::Sender<Visitor>) {
        self.shared().callers = Some(callers);
    }

    fn request(
        self: &Arc<Self>,
        kind: PipeKind,
        message: impl FnOnce(Uuid) -> Value,
    ) -> Result<Pipe> {
        let id = Uuid::now_v7();
        let mut shared = self.shared();
        let outgoing = self
            .outgoing()
            .ok_or_else(|| Error::Text(text!("Kodosi could not reach the connection service.")))?;
        let pipe = self.route(&mut shared, id, &outgoing, kind);
        drop(shared);
        outgoing
            .control
            .send(text(&message(id)))
            .map_err(|_| Error::Closed)?;
        Ok(pipe)
    }

    fn route(
        self: &Arc<Self>,
        shared: &mut Shared,
        id: Uuid,
        outgoing: &Outgoing,
        kind: PipeKind,
    ) -> Pipe {
        let (incoming, received) = channel::inbox();
        shared.routes.insert(id, Route { kind, incoming });
        Pipe {
            id,
            link: Arc::clone(self),
            outgoing: outgoing.clone(),
            incoming: received,
        }
    }

    /// The number of this connection.
    fn connected(&self, outgoing: Outgoing) -> u64 {
        let mut shared = self.shared();
        shared.routes.clear();
        for hosting in shared.hosting.values_mut() {
            hosting.announced = false;
        }
        self.line.send_modify(|line| {
            line.outgoing = Some(outgoing);
            line.connects += 1;
            line.down_since = None;
        });
        self.tell(&presence_message(shared.presence));
        drop(shared);
        self.announce();
        self.connects()
    }

    /// Another connection can have taken the place of this one.
    fn disconnected(&self, connection: u64) {
        let mut shared = self.shared();
        if self.connects() == connection {
            shared.routes.clear();
            self.line.send_modify(|line| {
                line.outgoing = None;
                line.down_since = (line.wanted > 0).then(tokio::time::Instant::now);
            });
        }
    }

    /// How often this device connected.
    pub(crate) fn connects(&self) -> u64 {
        self.line.borrow().connects
    }

    pub(crate) fn ups_and_downs(&self) -> watch::Receiver<Line> {
        self.line.subscribe()
    }

    pub(crate) fn down_since(&self) -> Option<tokio::time::Instant> {
        self.line.borrow().down_since
    }

    pub(crate) fn want(&self) -> Wanted<'_> {
        self.line.send_modify(|line| {
            line.wanted += 1;
            if line.outgoing.is_none() {
                line.down_since
                    .get_or_insert_with(tokio::time::Instant::now);
            }
        });
        Wanted(self)
    }

    fn announce(&self) {
        let mut shared = self.shared();
        if self.line.borrow().outgoing.is_none() {
            return;
        }
        for (session, hosting) in &mut shared.hosting {
            if !std::mem::replace(&mut hosting.announced, true) {
                let run = hosting.incarnation;
                self.tell(&json!({"type":"host","sessionId":session,"incarnationId":run}));
                if let Some(status) = &hosting.status {
                    self.tell(&status_message(*session, run, Some(status)));
                }
            }
        }
    }

    fn frame(&self, frame: &[u8]) {
        let Some((id, payload)) = frame
            .split_at_checked(PIPE_ID)
            .and_then(|(id, payload)| Some((Uuid::from_slice(id).ok()?, payload)))
        else {
            return;
        };
        let mut shared = self.shared();
        let Some(route) = shared.routes.get_mut(&id) else {
            return;
        };
        let optional = route.kind == PipeKind::View && route::optional(payload);
        if route
            .incoming
            .push(Bytes::copy_from_slice(payload), optional)
            .is_err()
        {
            shared.routes.remove(&id);
            self.tell(&json!({"type":"close","pipe":id}));
        }
    }

    fn message(self: &Arc<Self>, value: &Value) -> Result<Option<wire::Notice>> {
        let mut shared = self.shared();
        match wire::text(value, "type")? {
            "pong" => {}
            "changed" => return Ok(Some(wire::Notice::Changed(wire::Change::read(value)?))),
            "terminal" => {
                return Ok(Some(wire::Notice::Terminal(wire::TerminalNotice::read(
                    value,
                )?)));
            }
            "unhosted" => {
                if let Some(hosting) = shared.hosting.get_mut(&wire::id(value, "sessionId")?) {
                    hosting.announced = false;
                    drop(hosting.events.try_send(HostEvent::Refused(refusal(value))));
                }
            }
            "accessChanged" => {
                if let Some(hosting) = shared.hosting.get(&wire::id(value, "sessionId")?) {
                    drop(hosting.events.try_send(HostEvent::AccessChanged));
                }
            }
            "viewer" => {
                let hosting = shared.hosting.get(&wire::id(value, "sessionId")?);
                let events = hosting.map(|hosting| hosting.events.clone());
                self.hand_on(
                    &mut shared,
                    PipeKind::View,
                    value,
                    events,
                    HostEvent::Viewer,
                )?;
            }
            "caller" => {
                let callers = shared.callers.clone();
                self.hand_on(&mut shared, PipeKind::Call, value, callers, |caller| caller)?;
            }
            "hosts" => return Ok(Some(wire::Notice::Hosts(wire::hosts(value)?))),
            "presence" => {
                return Ok(Some(wire::Notice::Elsewhere(serde_json::from_value(
                    value.clone(),
                )?)));
            }
            "closed" => {
                if let Some(route) = shared.routes.remove(&wire::id(value, "pipe")?)
                    && value["status"].as_u64().unwrap_or(0) != 0
                {
                    route.incoming.fail(refusal(value));
                }
            }
            _ => return Err(invalid("Unsupported device connection message.")),
        }
        Ok(None)
    }

    /// Gives a visitor to whoever it asks for, or closes its pipe.
    fn hand_on<T>(
        self: &Arc<Self>,
        shared: &mut Shared,
        kind: PipeKind,
        value: &Value,
        to: Option<mpsc::Sender<T>>,
        event: impl FnOnce(Visitor) -> T,
    ) -> Result<()> {
        let id = wire::id(value, "pipe")?;
        let (user, device) = (
            wire::text(value, "userId")?.to_owned(),
            wire::text(value, "deviceId")?.to_owned(),
        );
        let outgoing = self.outgoing().ok_or(Error::Closed)?;
        match to.and_then(|to| to.try_reserve_owned().ok()) {
            Some(place) => {
                let pipe = self.route(shared, id, &outgoing, kind);
                place.send(event(Visitor { pipe, user, device }));
            }
            None => self.tell(&json!({"type":"close","pipe":id})),
        }
        Ok(())
    }
}

fn refusal(value: &Value) -> Error {
    Error::Backend {
        status: value["status"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .unwrap_or(500),
        message: super::super::http::backend_text(&serde_json::json!({"error": value["message"]}))
            .unwrap_or_else(|| text!("The Kodosi server could not complete the request.")),
        limit: None,
    }
}

struct Hearing {
    heard: tokio::time::Instant,
    sent: Option<tokio::time::Instant>,
    answer_by: Option<tokio::time::Instant>,
    checked: Moment,
}

impl Hearing {
    const fn new(now: Moment) -> Self {
        Self {
            heard: now.monotonic,
            sent: None,
            answer_by: None,
            checked: now,
        }
    }

    const fn heard(&mut self, now: tokio::time::Instant) {
        self.heard = now;
        self.sent = None;
        self.answer_by = None;
    }

    fn sent(&mut self, now: tokio::time::Instant) {
        self.sent.get_or_insert(now);
    }

    fn expect(&mut self, now: tokio::time::Instant) {
        self.answer_by.get_or_insert(now + WAKE_ANSWER);
    }

    fn silent(&self, now: tokio::time::Instant) -> bool {
        now.saturating_duration_since(self.heard) > SILENCE
            || self.answer_by.is_some_and(|by| now >= by)
    }

    fn asks(&mut self, now: Moment) -> bool {
        let slept = self.checked.slept_until(now);
        self.checked = now;
        let unanswered = self
            .sent
            .is_some_and(|at| now.monotonic.saturating_duration_since(at) >= UNANSWERED);
        let asks = slept || (unanswered && self.answer_by.is_none());
        if asks {
            self.answer_by.get_or_insert(now.monotonic + WAKE_ANSWER);
        }
        asks
    }
}

pub(crate) async fn run(
    network: &BackendClient,
    credentials: &Credentials,
    notices: &mpsc::UnboundedSender<wire::Notice>,
) -> Result<()> {
    let socket = socket(network, credentials).await?;
    let (mut sink, mut stream) = socket.split();
    let (control, mut controls) = mpsc::unbounded_channel();
    let (frames, mut waiting) = mpsc::channel(WAITING_FRAMES);
    let link = Arc::clone(&network.inner.link);
    let connection = link.connected(Outgoing {
        runtime: Handle::current(),
        control,
        frames,
    });
    let _disconnect = DropGuard::new(connection, |connection| link.disconnected(connection));
    for surface in ["sessions", "friends", "devices", "projects"] {
        drop(notices.send(wire::Notice::Changed(wire::Change::of(surface))));
    }
    let sent = Notify::new();
    let writer = async {
        loop {
            let message = tokio::select! {
                biased;
                Some(message) = controls.recv() => message,
                Some(message) = waiting.recv() => message,
                else => return Err(Error::Closed),
            };
            let frame = matches!(message, Message::Binary(_));
            tokio::time::timeout(SEND, sink.send(message))
                .await
                .map_err(|_| Error::Closed)?
                .map_err(|_| Error::Closed)?;
            if frame {
                sent.notify_one();
            }
        }
    };
    let reader = async {
        let mut heartbeat = tokio::time::interval(Duration::from_secs(20));
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut check = tokio::time::interval(WAKE_CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut presence = tokio::time::interval_at(
            tokio::time::Instant::now() + PRESENCE_REFRESH,
            PRESENCE_REFRESH,
        );
        presence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut hearing = Hearing::new(Moment::now());
        let ping = || link.tell(&json!({"type":"ping"}));
        loop {
            tokio::select! {
                _ = heartbeat.tick() => ping(),
                _ = presence.tick() => link.refresh_presence(),
                _ = check.tick() => {
                    let now = Moment::now();
                    if hearing.asks(now) {
                        ping();
                    }
                    if hearing.silent(now.monotonic) {
                        return Err(Error::Closed);
                    }
                }
                () = sent.notified() => hearing.sent(tokio::time::Instant::now()),
                () = link.probed.notified() => {
                    ping();
                    hearing.expect(tokio::time::Instant::now());
                }
                () = network.inner.friends_changed.notified() => drop(notices.send(wire::Notice::Changed(wire::Change::of("friends")))),
                incoming = stream.next() => {
                    let message = incoming.ok_or(Error::Closed)?.map_err(|error| invalid(error.to_string()))?;
                    hearing.heard(tokio::time::Instant::now());
                    match message {
                        Message::Binary(frame) => link.frame(&frame),
                        Message::Text(message) => {
                            if message.len() > 16 * 1024 {
                                return Err(invalid("Device connection message exceeds its size limit."));
                            }
                            let value: Value = serde_json::from_str(&message)?;
                            if value.get("type").and_then(Value::as_str) == Some("relayed") {
                                let (pipe, grant) = peers::Grant::read(&value)?;
                                if let Ok(peers) = network.peers(credentials) {
                                    peers.relayed(pipe, grant);
                                }
                            } else if let Some(notice) = link.message(&value)? {
                                drop(notices.send(notice));
                            }
                        }
                        Message::Ping(_) | Message::Pong(_) => {}
                        Message::Close(_) => return Err(Error::Closed),
                        Message::Frame(_) => return Err(invalid("Unexpected device connection payload.")),
                    }
                }
            }
        }
    };
    tokio::select! {
        result = writer => result,
        result = reader => result,
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    fn connect(link: &Arc<Link>) -> mpsc::UnboundedReceiver<Message> {
        let (control, controls) = mpsc::unbounded_channel();
        let (frames, _waiting) = mpsc::channel(1);
        link.connected(Outgoing {
            runtime: Handle::current(),
            control,
            frames,
        });
        controls
    }

    fn messages(controls: &mut mpsc::UnboundedReceiver<Message>) -> Vec<Value> {
        let mut messages = Vec::new();
        while let Ok(Message::Text(text)) = controls.try_recv() {
            messages.push(serde_json::from_str(&text).unwrap());
        }
        messages
    }

    #[tokio::test]
    async fn each_new_device_connection_hears_the_terminal_and_then_its_status() {
        let link = Arc::new(Link::default());
        let hosted = link.host(Uuid::now_v7(), Uuid::now_v7());
        let status = TerminalStatus {
            program: Some("claude".to_owned()),
            account: Some(1),
            state: Some(crate::terminal::ProgramState::Working),
            ..TerminalStatus::default()
        };
        hosted.share(Some(status.clone()));
        let mut first = connect(&link);
        let sent = messages(&mut first);
        assert_eq!(sent[2]["status"]["account"], 1);
        assert_eq!(
            sent.iter()
                .map(|message| message["type"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["presence", "host", "status"]
        );
        assert_eq!(
            serde_json::from_value::<TerminalStatus>(sent[2]["status"].clone()).unwrap(),
            status
        );
        hosted.share(None);
        assert_eq!(messages(&mut first)[0]["status"], Value::Null);
        link.disconnected(1);
        let mut second = connect(&link);
        assert_eq!(messages(&mut second).len(), 2);
        link.disconnected(1);
        hosted.share(Some(status));
        assert_eq!(messages(&mut second).len(), 1, "the second one goes on");
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_a_pipe_on_another_thread_closes_it_after_queued_data() {
        let link = Arc::new(Link::default());
        let (control, _controls) = mpsc::unbounded_channel();
        let (frames, mut waiting) = mpsc::channel(1);
        link.connected(Outgoing {
            runtime: Handle::current(),
            control,
            frames,
        });
        let pipe = link.call("computer").await.unwrap();
        let id = pipe.id();
        pipe.send(&mut Some(vec![1])).await.unwrap();
        std::thread::spawn(move || drop(pipe)).join().unwrap();
        assert!(waiting.try_recv().unwrap().is_binary());
        let closed = tokio::time::timeout(SEND, waiting.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(closed, text(&json!({"type":"close","pipe":id})));
    }

    #[tokio::test]
    async fn the_device_drops_a_trial_but_never_a_call_or_revocation_on_overflow() {
        let link = Arc::new(Link::default());
        let mut controls = connect(&link);
        let mut view = link.open(Uuid::now_v7(), Uuid::now_v7()).await.unwrap();
        let call = link.call("computer").await.unwrap();
        for pipe in [&view, &call] {
            let mut frame = pipe.id.as_bytes().to_vec();
            frame.resize(PIPE_ID + 64 * 1024, 0);
            for _ in 0..channel::INCOMING_BYTES / (64 * 1024) {
                link.frame(&frame);
            }
            frame[PIPE_ID] = 3;
            frame[PIPE_ID + 8] = 1;
            link.frame(&frame);
        }
        let closed: Vec<_> = messages(&mut controls)
            .into_iter()
            .filter(|notice| notice["type"] == "close")
            .collect();
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0]["pipe"], call.id.to_string());
        assert_eq!(view.receive().await.unwrap().unwrap()[0], 0);
        let mut next = view.id.as_bytes().to_vec();
        next.resize(PIPE_ID + 64 * 1024, 1);
        link.frame(&next);
        link.message(&json!({"type":"closed","pipe":view.id,"status":403}))
            .unwrap();
        for _ in 1..channel::INCOMING_BYTES / (64 * 1024) {
            assert_eq!(view.receive().await.unwrap().unwrap()[0], 0);
        }
        assert_eq!(view.receive().await.unwrap().unwrap()[0], 1);
        assert!(matches!(
            view.receive().await,
            Err(Error::Backend { status: 403, .. })
        ));
    }

    #[tokio::test]
    async fn a_viewer_notice_without_its_person_opens_no_pipe_and_the_link_goes_on() {
        let link = Arc::new(Link::default());
        let session = Uuid::now_v7();
        let _controls = connect(&link);
        let notice = |user: Value| json!({"type":"viewer","pipe":Uuid::now_v7(),"sessionId":session,"userId":user,"deviceId":"phone"});
        let (read, refused) = std::sync::mpsc::channel();
        std::thread::spawn({
            let (link, notice) = (Arc::clone(&link), notice(json!(7)));
            move || read.send(link.message(&notice).is_err()).unwrap()
        });
        assert_eq!(refused.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert!(link.shared.lock().unwrap().routes.is_empty());
        let mut hosted = link.host(session, Uuid::now_v7());
        assert!(link.message(&notice(json!("friend"))).unwrap().is_none());
        assert!(matches!(
            hosted.events.try_recv(),
            Ok(HostEvent::Viewer(visitor)) if visitor.user == "friend"
        ));
    }
}
