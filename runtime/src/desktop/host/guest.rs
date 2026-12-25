//! A window of this computer that a session on another of the owner's computers uses.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    mem::DropGuard,
    sync::{Arc, Mutex},
};

use futures_util::{FutureExt as _, StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{CALL, Caller, Desktop, Session, lock, run::WindowRun, short, viewer::Viewer};
use crate::{
    check::Checked as _,
    desktop::{
        DesktopCode as Code, DesktopComputer, DesktopIntent as Intent, DesktopReply as Reply,
        DesktopState as State, DesktopTool as Tool,
    },
    network::BackendClient,
    pipe::PipeEnds,
};

pub(super) const MAX_PENDING: usize = 16;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum WindowLink {
    Control { run: Uuid },
    View { run: Uuid, seat: Uuid, name: String },
}

impl WindowLink {
    pub(super) fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum Request {
    Owner { seat: Uuid, intent: Intent },
    Agent { request: String, tool: Tool },
    Leave { seat: Uuid },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum Answer {
    Owner { state: State },
    Agent { result: Reply },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum Update {
    Answer {
        id: Uuid,
        value: Box<Answer>,
    },
    Changed {
        state: Box<State>,
        seat: Option<Uuid>,
    },
    Ended {
        reason: Code,
    },
}

/// The session on another computer that asks for the window.
pub(super) struct Origin {
    pub(super) run: Uuid,
    pub(super) device: String,
    pub(super) ended: CancellationToken,
    /// The people there who look at the window or work in it, by their seats.
    viewers: Mutex<HashMap<Uuid, CancellationToken>>,
}

impl Origin {
    pub(super) fn new(run: Uuid, device: String, ended: CancellationToken) -> Self {
        Self {
            run,
            device,
            ended,
            viewers: Mutex::default(),
        }
    }

    pub(super) fn viewer(&self, seat: Uuid) -> Option<Viewer> {
        let mut viewers = lock(&self.viewers);
        let full = viewers.len() > crate::limits::TERMINAL_VIEWERS_MOST;
        if seat.is_nil() || full && !viewers.contains_key(&seat) {
            return None;
        }
        let lifetime = viewers.entry(seat);
        Some(Viewer::Remote {
            connection: seat,
            device: self.device.clone(),
            lifetime: lifetime.or_insert_with(|| self.ended.child_token()).clone(),
        })
    }

    fn leave(&self, seat: Uuid) {
        if let Some(lifetime) = lock(&self.viewers).remove(&seat) {
            lifetime.cancel();
        }
    }

    pub(super) fn name(&self, host: &Desktop) -> String {
        lock(&host.0.computers)
            .iter()
            .find(|computer| computer.device == self.device)
            .map_or_else(|| "Kodosi".into(), |computer| computer.name.clone())
    }
}

impl Desktop {
    pub(crate) fn connect(&self, network: &BackendClient) {
        let host = Arc::downgrade(&self.0);
        network.listen_for_windows(Arc::new(move |device, open, ended| {
            let host = host.clone();
            async move {
                let link = serde_json::from_str(&open).ok()?;
                let host = Desktop(host.upgrade()?);
                host.accept(device, link, ended).await
            }
            .boxed()
        }));
        let _configured = self.0.network.set(network.clone());
    }

    pub(crate) fn computers(&self, devices: &BTreeMap<String, String>, online: &BTreeSet<String>) {
        let identity = self.0.network.get().and_then(BackendClient::identity);
        *lock(&self.0.computers) = devices
            .iter()
            .filter(|(device, name)| {
                identity
                    .as_ref()
                    .is_some_and(|me| me.enrolled && me.device_id != **device)
                    && online.contains(*device)
                    && short(device)
                    && short(name)
            })
            .take(64)
            .map(|(device, name)| DesktopComputer {
                device: device.clone(),
                name: name.clone(),
            })
            .collect();
        let removed = |run: &WindowRun| {
            let origin = run.channel.origin.as_ref().map(|origin| &origin.device);
            let route = || run.route.as_ref().map(|route| &route.computer.device);
            origin
                .or_else(route)
                .is_some_and(|device| !devices.contains_key(device))
        };
        self.held(removed, |run| run.end(Code::Refused));
    }

    // Only reached after the encrypted device call has proved the owner's
    // identity. A video attachment must also match its original control link.
    async fn accept(
        self,
        device: String,
        link: WindowLink,
        ended: CancellationToken,
    ) -> Option<PipeEnds> {
        match link {
            WindowLink::Control { run } => {
                let session = self.channel(Some(Origin::new(run, device, ended)));
                let (to_actor, receiver) = mpsc::channel(8);
                let (sender, from_actor) = mpsc::channel(8);
                tokio::spawn(serve(
                    session,
                    PipeEnds {
                        sender: to_actor,
                        receiver: from_actor,
                    },
                ));
                Some(PipeEnds { sender, receiver })
            }
            WindowLink::View { run, seat, name } => {
                if seat.is_nil() || !short(&name) {
                    return None;
                }
                let asks = |held: &WindowRun| {
                    held.channel.origin.as_ref().is_some_and(|origin| {
                        origin.run == run && origin.device == device && !origin.ended.is_cancelled()
                    })
                };
                let channel = self.held(asks, |held| Arc::clone(&held.channel))?;
                let viewer = Viewer::Remote {
                    connection: seat,
                    device: device.clone(),
                    lifetime: ended,
                };
                let host = self;
                Session { host, channel }
                    .native_watch(viewer, device, name)
                    .await
                    .ok()
            }
        }
    }
}

/// What the other computer asks for one of its people or for its agent. Some things only a device of
/// this computer may ask.
fn respond<'a>(
    session: &'a Session,
    origin: &Origin,
    request: Request,
) -> Option<BoxFuture<'a, Answer>> {
    Some(match request {
        Request::Owner {
            intent: Intent::LiveReady {} | Intent::LiveChoose { .. } | Intent::LiveWindow { .. },
            ..
        } => return None,
        Request::Owner { seat, intent } if intent.is_valid() => {
            let asked = session.owner(origin.viewer(seat)?, intent);
            asked.map(|state| Answer::Owner { state }).boxed()
        }
        Request::Agent { request, tool } if short(&request) => async move {
            let result = if session.watchable() {
                session.use_tool(Caller::Peer, &request, tool).await
            } else {
                Err(Code::SharingOff)
            };
            Answer::Agent {
                result: result.unwrap_or_else(Reply::failed),
            }
        }
        .boxed(),
        _ => return None,
    })
}

pub(super) async fn serve(session: Session, mut link: PipeEnds) {
    let _close = DropGuard::new((), |()| session.close());
    let Some(origin) = session.channel.origin.as_ref() else {
        return;
    };
    let mut changes = session.subscribe();
    let mut calls = FuturesUnordered::new();
    let mut started = false;
    let mut finished = false;
    let expiry = Instant::now() + CALL * 2;
    let send = async |update: Update| {
        let Ok(message) = serde_json::to_vec(&update) else {
            return false;
        };
        tokio::select! {
            biased;
            () = origin.ended.cancelled() => false,
            result = timeout(CALL, link.sender.send(message)) => matches!(result, Ok(Ok(()))),
        }
    };
    loop {
        if finished && calls.is_empty() {
            let reason = lock(&session.channel.ended).unwrap_or(Code::TargetGone);
            if send(Update::Ended { reason }).await {
                tokio::select! {
                    () = origin.ended.cancelled() => (),
                    () = link.sender.closed() => (),
                    () = tokio::time::sleep(CALL) => (),
                }
            }
            break;
        }
        let update = tokio::select! {
            biased;
            () = origin.ended.cancelled() => break,
            changed = changes.changed(), if !finished => {
                if changed.is_err() { break; }
                let held = lock(&session.host.0.run);
                changes.borrow_and_update();
                let Some(run) = held.as_ref().filter(|run| session.uses(run)) else {
                    finished = true;
                    continue;
                };
                started = true;
                let seat = match &run.owner {
                    Some(Viewer::Remote { connection, .. }) => Some(*connection),
                    _ => None,
                };
                let viewer = Viewer::Remote {
                    connection: seat.unwrap_or_default(),
                    device: origin.device.clone(),
                    lifetime: origin.ended.clone(),
                };
                let state = Box::new(session.visible(Some(run), &viewer));
                Update::Changed { state, seat }
            }
            () = tokio::time::sleep_until(expiry), if !started && !finished => break,
            Some((id, value)) = calls.next() => Update::Answer { id, value: Box::new(value) },
            incoming = link.receiver.recv(), if !finished && calls.len() < MAX_PENDING => {
                let Some(bytes) = incoming else { break };
                if bytes.len() > ::desktop::MAX_REQUEST { break; }
                let Ok((id, request)) = serde_json::from_slice(&bytes) else { break };
                if let Request::Leave { seat } = request {
                    origin.leave(seat);
                    continue;
                }
                let Some(answer) = respond(&session, origin, request) else { break };
                calls.push(answer.map(move |value| (id, value)));
                continue;
            }
        };
        if !send(update).await {
            break;
        }
    }
}
