//! A window of this computer that a session on another of the owner's computers uses.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Weak,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use super::*;

pub(super) const MAX_PENDING: usize = 16;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(crate) enum WindowLink {
    Control { run: Uuid },
    View { run: Uuid, seat: Uuid, name: String },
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
pub(super) enum Update {
    Answer {
        id: Uuid,
        value: Box<CanvasAnswer>,
    },
    Changed {
        state: Box<State>,
        seat: Option<Uuid>,
    },
    Ended {
        reason: String,
    },
}

pub(super) struct Origin {
    pub(super) run: Uuid,
    pub(super) ended: CancellationToken,
    pub(super) device: String,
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
        if seat.is_nil()
            || (!viewers.contains_key(&seat)
                && viewers.len() >= crate::protocol::TERMINAL_VIEWERS_MOST + 1)
        {
            return None;
        }
        Some(Viewer::Remote {
            connection: seat,
            device: self.device.clone(),
            lifetime: viewers
                .entry(seat)
                .or_insert_with(|| self.ended.child_token())
                .clone(),
        })
    }

    pub(super) fn name(&self, host: &Desktop) -> String {
        lock(&host.0.computers)
            .iter()
            .find(|c| c.device == self.device)
            .map_or_else(|| "Kodosi".into(), |c| c.name.clone())
    }
}

pub(crate) struct Listener(Weak<Host>);

impl Desktop {
    pub(crate) fn connect(&self, network: &BackendClient) {
        network.listen_for_windows(Listener(Arc::downgrade(&self.0)));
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
        let removed = lock(&self.0.run).as_ref().and_then(|run| {
            let device = run
                .channel
                .origin
                .as_ref()
                .map(|o| &o.device)
                .or_else(|| run.route.as_ref().map(|route| &route.computer.device))?;
            (!devices.contains_key(device)).then(|| (run.channel.clone(), run.id.clone()))
        });
        if let Some((channel, id)) = removed {
            Session {
                host: self.clone(),
                channel,
            }
            .stop(Some(&id), "refused");
        }
    }
}

impl Listener {
    // Only reached after the encrypted device call has proved the owner's
    // identity. A video attachment must also match its original control link.
    pub(crate) async fn accept(
        &self,
        device: String,
        link: WindowLink,
        ended: CancellationToken,
    ) -> Option<PipeEnds> {
        let host = Desktop(self.0.upgrade()?);
        match link {
            WindowLink::Control { run } => {
                let session = host.channel(Some(Origin::new(run, device, ended)));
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
                let channel = {
                    let held = lock(&host.0.run);
                    let channel = held.as_ref()?.channel.clone();
                    let origin = channel.origin.as_ref()?;
                    if origin.run != run || origin.device != device || origin.ended.is_cancelled() {
                        return None;
                    }
                    channel
                };
                let viewer = Viewer::Remote {
                    connection: seat,
                    device: device.clone(),
                    lifetime: ended,
                };
                Session { host, channel }
                    .native_watch(viewer, device, name)
                    .await
                    .ok()
            }
        }
    }
}

async fn respond(session: &Session, origin: &Origin, id: Uuid, request: Request) -> Option<Update> {
    let value = match request {
        Request::Owner { seat, intent } => {
            if !intent.is_valid()
                || matches!(
                    intent,
                    Intent::LiveReady { .. }
                        | Intent::LiveChoose { .. }
                        | Intent::LiveWindow { .. }
                )
            {
                return None;
            }
            session.native_owner(origin.viewer(seat)?, intent).await
        }
        Request::Agent { request, tool } => {
            if !short(&request) {
                return None;
            }
            let result = if session.watchable() {
                session.use_tool(Caller::Peer, &request, tool).await
            } else {
                Err("sharing_off")
            }
            .unwrap_or_else(|code| Reply::Failed {
                code: code.into(),
                message: None,
            });
            CanvasAnswer::DesktopTool { result }
        }
        Request::Leave { .. } => return None,
    };
    Some(Update::Answer {
        id,
        value: Box::new(value),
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
            let reason = lock(&session.channel.ended)
                .unwrap_or("target_gone")
                .to_owned();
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
                let Some(run) = held.as_ref().filter(|r| session.same(r)) else {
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
            Some(answer) = calls.next() => {
                let Some(answer) = answer else { break };
                answer
            }
            incoming = link.receiver.recv(), if !finished && calls.len() < MAX_PENDING => {
                let Some(bytes) = incoming else { break };
                if bytes.len() > ::desktop::MAX_REQUEST { break; }
                let Ok((id, request)) = serde_json::from_slice(&bytes) else { break };
                if let Request::Leave { seat } = request {
                    if let Some(lifetime) = lock(&origin.viewers).remove(&seat) {
                        lifetime.cancel();
                    }
                    continue;
                }
                calls.push(respond(&session, origin, id, request));
                continue;
            }
        };
        if !send(update).await {
            break;
        }
    }
}
