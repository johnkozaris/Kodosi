//! The way of a computer's app to its host, which is a process of its own and may start again.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::AtomicU64,
};

use kodosi_runtime::{
    local_host::{self, TerminalFrame},
    protocol::ClientKind,
    text::Text,
};
use tokio::sync::{
    mpsc::{self, error::TrySendError},
    oneshot,
};

use super::{pending::Pending, *};

const COMMAND_QUEUE: usize = 128;
const TERMINAL_QUEUE: usize = 64;
const VIDEO_QUEUE: usize = 4;
const RECONNECT_FIRST: Duration = Duration::from_millis(250);
const RECONNECT_LAST: Duration = Duration::from_secs(30);

fn lost() -> Text {
    text!("The Kodosi host stopped before it answered, and Kodosi did not send the request again.")
}

/// Hands something to a task that must not hold up the app.
fn give<T>(queue: &mpsc::Sender<T>, item: T, closed: i32) -> Done {
    queue.try_send(item).map_err(|error| match error {
        TrySendError::Full(_) => KODOSI_FFI_BUSY,
        TrySendError::Closed(_) => closed,
    })
}

enum ToHost {
    Command(Box<CommandEnvelope>),
    QuietStop(Instant, oneshot::Sender<bool>),
}

#[derive(Clone)]
pub(super) struct Link {
    queue: Arc<Mutex<mpsc::Sender<ToHost>>>,
    pending: Arc<Pending>,
    root: PathBuf,
}

pub(super) struct Runner {
    client: local_host::Client,
    queue: mpsc::Receiver<ToHost>,
}

pub(super) struct Connected {
    pub(super) incarnation: Uuid,
    outbox: mpsc::Sender<Outgoing>,
    unacknowledged: Arc<Mutex<Unacknowledged>>,
}

enum Outgoing {
    Input(Bytes),
    Control(Box<CommandEnvelope>),
}

#[derive(Default)]
struct Unacknowledged {
    bytes: usize,
    frames: VecDeque<usize>,
}

impl Link {
    pub(super) async fn open(config: &Config) -> Result<(Self, Runner), Error> {
        let client = local_host::connect_or_start(&config.data_root, ClientKind::App).await?;
        let (queue, receiver) = mpsc::channel(COMMAND_QUEUE);
        let link = Self {
            queue: Arc::new(Mutex::new(queue)),
            pending: Arc::default(),
            root: config.data_root.clone(),
        };
        Ok((
            link,
            Runner {
                client,
                queue: receiver,
            },
        ))
    }

    pub(super) async fn stop_if_quiet(&self) -> bool {
        let (reply, result) = oneshot::channel();
        let deadline = Instant::now() + STOP_BUDGET;
        if lock(&self.queue)
            .try_send(ToHost::QuietStop(deadline, reply))
            .is_err()
        {
            return false;
        }
        let accepted = result.await.unwrap_or(false);
        // At this point the host has committed. Even if another process acquires
        // the lock first, never force a second stop or restart the old host.
        if accepted && let Err(error) = local_host::wait_until_stopped(&self.root).await {
            tracing::warn!(%error, "the update did not see the host lock released");
        }
        accepted
    }

    pub(super) fn command(&self, envelope: CommandEnvelope) -> Done {
        self.pending.submit(envelope, |command| {
            let command = ToHost::Command(Box::new(command));
            give(&lock(&self.queue), command, KODOSI_FFI_RUNTIME_STOPPED)
        })
    }

    pub(super) fn connect_terminal(
        &self,
        instance: &Instance,
        session: Uuid,
        subscription: Arc<SubscriptionState>,
    ) -> Done {
        let root = self.root.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            tokio::select! {
                biased;
                () = subscription.cancel.cancelled() => {}
                () = stream_terminal(&root, &state, session, &subscription) => {}
            }
            subscription.retire();
            lock(&subscription.connected).take();
            state.remove(session, &subscription);
        })
    }

    pub(super) fn watch_video(
        &self,
        instance: &Instance,
        pipe: Uuid,
        watch: Arc<video::Watch>,
    ) -> Done {
        let root = self.root.clone();
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            tokio::select! {
                biased;
                () = watch.cancel.cancelled() => {}
                () = keep_video(&root, &state, pipe, &watch) => {}
            }
            watch.retire();
        })
    }

    /// The host may stop and start again. That does not end the link.
    pub(super) fn stopped(&self) -> std::future::Pending<()> {
        std::future::pending()
    }

    pub(super) fn shutdown(&self) -> std::future::Ready<()> {
        std::future::ready(())
    }
}

impl Connected {
    pub(super) fn control(
        &self,
        _instance: &Instance,
        _subscription: &Arc<SubscriptionState>,
        envelope: CommandEnvelope,
    ) -> Done {
        let control = Outgoing::Control(Box::new(envelope));
        give(&self.outbox, control, KODOSI_FFI_SESSION_NOT_FOUND)
    }

    pub(super) fn input(&self, _instance: &Instance, _session: Uuid, bytes: &[u8]) -> Done {
        if bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
            return Err(KODOSI_FFI_PAYLOAD_TOO_LARGE);
        }
        let mut waiting = lock(&self.unacknowledged);
        if waiting.bytes + bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
            return Err(KODOSI_FFI_BUSY);
        }
        let input = Outgoing::Input(Bytes::copy_from_slice(bytes));
        give(&self.outbox, input, KODOSI_FFI_SESSION_NOT_FOUND)?;
        waiting.bytes += bytes.len();
        waiting.frames.push_back(bytes.len());
        Ok(())
    }
}

impl Runner {
    pub(super) fn spawn(self, instance: &Instance) -> Done {
        let state = Arc::clone(&instance.state);
        let link = instance.link.clone();
        link.pending.monitor(instance)?;
        instance.spawn(async move {
            let cancel = state.cancel.clone();
            tokio::select! {
                biased;
                () = cancel.cancelled() => {}
                () = self.run(link, &state) => {}
            }
        })
    }

    async fn run(self, link: Link, state: &State) {
        let Self {
            mut client,
            mut queue,
        } = self;
        loop {
            if serve(client, queue, &link.pending, state).await {
                // Acknowledged updates retire this link. Reconnecting would start
                // another copy of the old host while the desktop is quitting.
                return;
            }
            link.pending.fail_all(state, &json!(lost()));
            client = reconnect(&link.root).await;
            let (sender, receiver) = mpsc::channel(COMMAND_QUEUE);
            *lock(&link.queue) = sender;
            queue = receiver;
        }
    }
}

async fn serve(
    mut client: local_host::Client,
    mut queue: mpsc::Receiver<ToHost>,
    pending: &Pending,
    state: &State,
) -> bool {
    for event in std::mem::take(&mut client.initial_events) {
        pending.deliver(state, event);
    }
    let (mut events, mut commands) = client.split();
    loop {
        let reading = async {
            loop {
                match events.next().await {
                    Ok(frame) => receive(frame, pending, state),
                    Err(error) => {
                        tracing::warn!(%error, "the connection to the Kodosi host closed; reconnecting");
                        return;
                    }
                }
            }
        };
        let writing = async {
            while let Some(request) = queue.recv().await {
                let command = match request {
                    ToHost::Command(command) => command,
                    ToHost::QuietStop(deadline, reply) => return Some((deadline, reply)),
                };
                if !pending.waiting(&command) {
                    continue;
                }
                let request = command.command.request_id().to_owned();
                match commands.command(command).await {
                    Ok(()) => {}
                    Err(Error::Invalid(message)) => {
                        pending.fail(state, &request, &json!(Text::plain(message)));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not write to the Kodosi host; reconnecting");
                        return None;
                    }
                }
            }
            None
        };
        let (deadline, reply) = tokio::select! {
            () = reading => return false,
            result = writing => match result {
                Some(reply) => reply,
                None => return false,
            },
        };
        if reply.is_closed() || Instant::now() >= deadline {
            continue;
        }
        // Preserve the command order and drain intervening events until this host
        // accepts or refuses. A refusal leaves the same link and UI in place.
        let stop = commands.stop_if_quiet(&mut events, |frame| receive(frame, pending, state));
        match tokio::time::timeout_at(deadline, stop).await {
            Ok(Ok(())) => {
                let _ = reply.send(true);
                return true;
            }
            Ok(Err(Error::HostBusy(_))) => {
                let _ = reply.send(false);
            }
            _ => return false,
        }
    }
}

fn receive(mut frame: Value, pending: &Pending, state: &State) {
    match frame.get("kind").and_then(Value::as_str) {
        Some("event") => {
            if let Some(event) = frame.get_mut("event") {
                pending.deliver(state, event.take());
            }
        }
        Some("rejected") => {
            if let (Some(request), Some(message)) = (
                frame.get("requestId").and_then(Value::as_str),
                frame.get("message"),
            ) {
                pending.fail(state, request, message);
            }
        }
        Some("resync") => {
            tracing::warn!(
                "the app fell behind the host's events, so answers in between may come late"
            );
        }
        _ => {}
    }
}

async fn reconnect(root: &Path) -> local_host::Client {
    let mut delay = RECONNECT_FIRST;
    loop {
        match local_host::connect_or_start(root, ClientKind::App).await {
            Ok(client) => {
                tracing::info!("reconnected to the Kodosi host");
                return client;
            }
            Err(error) => {
                tracing::warn!(%error, "could not reconnect to the Kodosi host");
            }
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_LAST);
    }
}

async fn stream_terminal(root: &Path, state: &State, session: Uuid, token: &SubscriptionState) {
    let mut client = match local_host::TerminalClient::connect(root, session, ClientKind::App).await
    {
        Ok(client) => client,
        Err(error) => {
            state.result(token, connect_code(&error));
            return;
        }
    };
    let restored = match local_host::read_terminal(&mut client.reader).await {
        Ok(TerminalFrame::Checkpoint {
            bytes,
            console,
            next_sequence,
        }) => restore(state, token, bytes, console, next_sequence).then_some(next_sequence),
        _ => None,
    };
    let Some(first) = restored else {
        state.result(token, KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED);
        return;
    };
    let next = AtomicU64::new(first);
    let (outbox, mut outgoing) = mpsc::channel(TERMINAL_QUEUE);
    let unacknowledged = Arc::new(Mutex::new(Unacknowledged::default()));
    *lock(&token.connected) = Some(Connected {
        incarnation: client.incarnation_id,
        outbox,
        unacknowledged: Arc::clone(&unacknowledged),
    });
    state.result(token, KODOSI_FFI_OK);
    let local_host::TerminalClient {
        mut reader,
        mut writer,
        ..
    } = client;
    let (reason, final_sequence) = tokio::select! {
        closed = read_frames(&mut reader, state, token, &next, &unacknowledged) => closed,
        () = write_frames(&mut writer, session, token, &mut outgoing) => (text!("The connection to the session ended."), next.load(Ordering::Acquire)),
    };
    state.control(
        token,
        json!({"type":"term.closed","reason":reason,"finalSequence":final_sequence}),
    );
}

async fn read_frames<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut local_host::FrameReader<R>,
    state: &State,
    token: &SubscriptionState,
    next: &AtomicU64,
    unacknowledged: &Mutex<Unacknowledged>,
) -> (Text, u64) {
    loop {
        let frame = match local_host::read_terminal(reader).await {
            Ok(frame) => frame,
            Err(error) => return (error.text(), next.load(Ordering::Acquire)),
        };
        match frame {
            TerminalFrame::Data { bytes, sequence } => {
                next.store(sequence.saturating_add(1), Ordering::Release);
                state.data(token, sequence, &bytes);
            }
            TerminalFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => state.control(
                token,
                json!({"type":"term.resize","rows":rows,"cols":cols,
                    "cellWidthPixels":cell.width,"cellHeightPixels":cell.height,"atSequence":at_sequence}),
            ),
            TerminalFrame::Checkpoint {
                bytes,
                console,
                next_sequence,
            } => {
                if !restore(state, token, bytes, console, next_sequence) {
                    return (
                        Text::plain("the terminal snapshot could not be restored"),
                        next.load(Ordering::Acquire),
                    );
                }
                next.store(next_sequence, Ordering::Release);
            }
            TerminalFrame::Closed {
                reason,
                final_sequence,
            } => return (reason, final_sequence),
            TerminalFrame::Answer(answer) => state.control(token, answer),
            TerminalFrame::InputAck {
                accepted,
                ended,
                shown,
                message,
            } => {
                {
                    let mut waiting = lock(unacknowledged);
                    if let Some(size) = waiting.frames.pop_front() {
                        waiting.bytes -= size;
                    }
                }
                if !accepted && !ended && !shown {
                    tracing::warn!(?message, "the terminal did not take the input");
                }
            }
        }
    }
}

async fn write_frames<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    session: Uuid,
    token: &SubscriptionState,
    outgoing: &mut mpsc::Receiver<Outgoing>,
) {
    loop {
        let written = tokio::select! {
            () = token.refresh.notified() => local_host::write_refresh(writer).await,
            item = outgoing.recv() => match item {
                Some(Outgoing::Input(bytes)) => local_host::write_input(writer, &bytes).await,
                Some(Outgoing::Control(command)) => local_host::write_control(writer, &command).await,
                None => return,
            },
        };
        if let Err(error) = written {
            tracing::info!(%session, %error, "the terminal connection closed");
            return;
        }
    }
}

async fn keep_video(root: &Path, state: &Arc<State>, pipe: Uuid, watch: &Arc<video::Watch>) {
    let mut delay = RECONNECT_FIRST;
    loop {
        match local_host::VideoClient::connect(root, pipe).await {
            Ok(client) => {
                delay = RECONNECT_FIRST;
                stream_video(client, Arc::clone(state), watch).await;
                tracing::info!(%pipe, "the video connection ended, so the app connects again");
            }
            Err(Error::NotFound) => return,
            Err(error) => tracing::info!(%pipe, %error, "the app could not watch a video"),
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_LAST);
    }
}

async fn stream_video(
    client: local_host::VideoClient,
    state: Arc<State>,
    watch: &Arc<video::Watch>,
) {
    let local_host::VideoClient {
        mut reader,
        mut writer,
    } = client;
    let (arrived, shown) = mpsc::channel(VIDEO_QUEUE);
    let (took, mut answers) = mpsc::channel(VIDEO_QUEUE);
    let reading = async move {
        while let Ok(next) = local_host::read_shown(&mut reader).await {
            if arrived.send(next).await.is_err() {
                return;
            }
        }
    };
    let writing = async move {
        while let Some(answer) = answers.recv().await {
            if local_host::write_took(&mut writer, answer).await.is_err() {
                return;
            }
        }
    };
    let carrying = async move {
        tokio::select! {
            () = reading => {}
            () = writing => {}
        }
    };
    tokio::join!(
        video::serve(state, Arc::clone(watch), shown, took),
        carrying
    );
}

fn restore(
    state: &State,
    token: &SubscriptionState,
    bytes: Bytes,
    console: bool,
    next_sequence: u64,
) -> bool {
    terminal::Checkpoint::new(bytes, console)
        .is_ok_and(|checkpoint| state.checkpoint(token, &checkpoint, next_sequence))
}

fn connect_code(error: &Error) -> i32 {
    match error {
        Error::Io(_) => KODOSI_FFI_RUNTIME_STOPPED,
        error => code(error),
    }
}
