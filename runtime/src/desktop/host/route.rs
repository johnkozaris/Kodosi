//! The way of a session to a window of another of its owner's computers.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Weak},
    time::Duration,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    CALL, Desktop, Host, Session,
    guest::{self, MAX_PENDING, Request, Update, WindowLink},
    run::{self, WindowRun},
    viewer::{self, Viewer},
};
use crate::{
    canvas::{CanvasAnswer, PipeEnds},
    desktop::{
        DesktopCode as Code, DesktopComputer, DesktopIntent as Intent, DesktopPhase as Phase,
        DesktopReply as Reply, DesktopState as State, DesktopTool as Tool,
    },
    network::BackendClient,
    protocol::check::{self, Checked as _},
    text::Text,
};

/// Longer than the longest wait for the agent on the other computer.
const ANSWER: Duration = Duration::from_secs(56);

struct Call {
    request: Request,
    reply: oneshot::Sender<CanvasAnswer>,
    viewer: Option<(Uuid, CancellationToken)>,
}

#[derive(Clone)]
pub(super) struct Route {
    pub(super) computer: DesktopComputer,
    run: Uuid,
    local: Uuid,
    holder: Option<Uuid>,
    send: mpsc::Sender<Call>,
    end: CancellationToken,
}

impl Route {
    pub(super) async fn open(
        session: &Session,
        computer: DesktopComputer,
        run: Uuid,
    ) -> Result<Self, Code> {
        let network = session.host.0.network.get().ok_or(Code::Unsupported)?;
        let end = CancellationToken::new();
        let link = timeout(
            CALL,
            network.window_link(&computer.device, WindowLink::Control { run }, end.clone()),
        )
        .await
        .map_err(|_| Code::Offline)?
        .map_err(|_| Code::Offline)?;
        Ok(Self::connected(session, computer, run, end, link))
    }

    fn connected(
        session: &Session,
        computer: DesktopComputer,
        run: Uuid,
        end: CancellationToken,
        link: PipeEnds,
    ) -> Self {
        let (send, calls) = mpsc::channel(MAX_PENDING);
        let local = Uuid::now_v7();
        let host = Arc::downgrade(&session.host.0);
        tokio::spawn(drive(link, calls, end.clone(), host, local));
        Self {
            computer,
            run,
            local,
            holder: None,
            send,
            end,
        }
    }

    pub(super) fn end(&self) {
        self.end.cancel();
    }

    fn seat(&self, viewer: &Viewer) -> Uuid {
        match viewer {
            Viewer::Local => self.local,
            Viewer::Remote { connection, .. } => *connection,
        }
    }

    pub(super) fn held_by_another(&self, viewer: &Viewer) -> bool {
        self.holder
            .is_some_and(|holder| holder != self.seat(viewer))
    }

    async fn call(&self, request: Request, viewer: Option<&Viewer>) -> Result<CanvasAnswer, Code> {
        let (reply, wait) = oneshot::channel();
        let viewer = match viewer {
            Some(Viewer::Remote {
                connection,
                lifetime,
                ..
            }) => Some((*connection, lifetime.clone())),
            _ => None,
        };
        self.send
            .try_send(Call {
                request,
                reply,
                viewer,
            })
            .map_err(|_| Code::Busy)?;
        // Nobody knows what a call did that ends without its answer, so the way there ends with it.
        let abandoned = self.end.clone().drop_guard();
        let value = timeout(ANSWER, wait)
            .await
            .map_err(|_| Code::OutcomeUnknown)?;
        abandoned.disarm();
        value.map_err(|_| Code::OutcomeUnknown)
    }

    pub(super) async fn tool(&self, request: &str, tool: Tool) -> Result<Reply, Code> {
        let request = request.to_owned();
        match self.call(Request::Agent { request, tool }, None).await? {
            CanvasAnswer::DesktopTool { result } => Ok(result),
            _ => Err(Code::OutcomeUnknown),
        }
    }

    pub(super) async fn owner(&self, viewer: &Viewer, intent: Intent) -> Result<State, Code> {
        let seat = self.seat(viewer);
        let request = Request::Owner { seat, intent };
        match self.call(request, Some(viewer)).await? {
            CanvasAnswer::Desktop { mut state } if viewer.live() && state.is_valid() => {
                state.computer = Some(self.computer.clone());
                Ok(state)
            }
            _ => Err(Code::Refused),
        }
    }

    pub(super) async fn watch(
        &self,
        network: &BackendClient,
        viewer: &Viewer,
        name: String,
    ) -> Result<PipeEnds, Text> {
        let unavailable = || Text::plain("This window is not available.");
        if !viewer.live() || self.end.is_cancelled() {
            return Err(unavailable());
        }
        let link = WindowLink::View {
            run: self.run,
            seat: self.seat(viewer),
            name,
        };
        timeout(
            CALL,
            network.window_link(&self.computer.device, link, self.end.child_token()),
        )
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
    }
}

async fn drive(
    mut pipe: PipeEnds,
    mut calls: mpsc::Receiver<Call>,
    end: CancellationToken,
    host: Weak<Host>,
    local: Uuid,
) {
    let _closed = end.clone().drop_guard();
    let mut reason = Code::TargetGone;
    let mut check = tokio::time::interval(Duration::from_secs(1));
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pending = HashMap::<Uuid, oneshot::Sender<CanvasAnswer>>::new();
    let mut viewers = HashSet::new();
    let mut leaves = FuturesUnordered::new();
    // Keep draining replies while the other direction is full. Otherwise two
    // full pipes could wait on each other and lose the final stop receipt.
    let mut room = None;
    loop {
        let (id, request) = tokio::select! {
            biased;
            () = end.cancelled() => break,
            _ = check.tick() => {
                let Some(host) = host.upgrade().map(Desktop) else { break };
                let live = host.held(|run| run.goes_by(local), |run| run.program.live());
                if live == Some(false) { break; }
                continue;
            }
            slot = pipe.sender.reserve(), if room.is_none() => {
                let Ok(slot) = slot else { break };
                room = Some(slot);
                continue;
            }
            Some(seat) = leaves.next(), if room.is_some() => {
                viewers.remove(&seat);
                (Uuid::nil(), Request::Leave { seat })
            }
            value = pipe.receiver.recv() => {
                let Some(value) = value else { break };
                let Ok(update) = serde_json::from_slice::<Update>(&value) else { break };
                match update {
                    Update::Answer { id, value } => {
                        let Some(reply) = pending.remove(&id) else { break };
                        drop(reply.send(*value));
                    }
                    Update::Changed { state, seat } => {
                        let Some(host) = host.upgrade().map(Desktop) else { break };
                        let followed = host.held(
                            |run| run.goes_by(local),
                            |run| run.follow(*state, seat),
                        );
                        if followed == Some(false) { break; }
                    }
                    Update::Ended { reason: there } => {
                        reason = there;
                        break;
                    }
                }
                continue;
            }
            call = calls.recv(), if room.is_some() && pending.len() < MAX_PENDING => {
                let Some(call) = call else { break };
                if let Some((seat, lifetime)) = call.viewer {
                    if lifetime.is_cancelled() { continue; }
                    if viewers.insert(seat) {
                        if viewers.len() > crate::protocol::TERMINAL_VIEWERS_MOST { break; }
                        leaves.push(async move { lifetime.cancelled().await; seat });
                    }
                }
                let id = Uuid::now_v7();
                pending.insert(id, call.reply);
                (id, call.request)
            }
        };
        let (Some(slot), Ok(message)) = (room.take(), serde_json::to_vec(&(id, request))) else {
            break;
        };
        slot.send(message);
    }
    if let Some(host) = host.upgrade().map(Desktop) {
        host.held(|run| run.goes_by(local), |run| run.end(reason));
    }
}

impl WindowRun {
    fn goes_by(&self, route: Uuid) -> bool {
        self.route.as_ref().is_some_and(|used| used.local == route)
    }

    /// Takes over what the other computer says of its window. False for something that it must not say.
    fn follow(&mut self, state: State, holder: Option<Uuid>) -> bool {
        let Some(route) = &mut self.route else {
            return true;
        };
        if state.run.as_deref() != Some(&self.id)
            || !state.is_valid()
            || state.mine && holder.is_none()
            || !state.controls.is_empty()
            || state.choice.is_some()
            || state.target.is_some()
        {
            return false;
        }
        if state.revision <= self.state.revision {
            return true;
        }
        if state.phase != Phase::Live || state.generation != self.state.generation {
            self.offered = None;
        }
        route.holder = holder;
        self.state = State {
            computer: Some(route.computer.clone()),
            ..state
        };
        true
    }
}

impl Session {
    pub(super) fn route(&self) -> Option<Route> {
        self.held(|_| true, |run| run.route.clone()).flatten()
    }
}

#[cfg(test)]
mod tests;
