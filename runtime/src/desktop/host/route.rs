//! The way of a session to a window of another of its owner's computers.

use std::sync::Weak;

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use tokio::sync::{mpsc, oneshot};

use super::{
    guest::{MAX_PENDING, Request, Update},
    *,
};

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
    ) -> Result<Self, &'static str> {
        let network = session.host.0.network.get().ok_or("unsupported")?;
        let end = CancellationToken::new();
        let link = timeout(
            CALL,
            network.window_link(&computer.device, WindowLink::Control { run }, end.clone()),
        )
        .await
        .map_err(|_| "offline")?
        .map_err(|_| "offline")?;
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
        tokio::spawn(drive(
            link,
            calls,
            end.clone(),
            Arc::downgrade(&session.channel),
            Arc::downgrade(&session.host.0),
            local,
        ));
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

    pub(super) fn visible(&self, viewer: &Viewer, run: &WindowRun) -> State {
        let mut state = run.state.clone();
        state.revision = *run.channel.revision.borrow();
        if !viewer.live() || self.holder.is_some_and(|id| id != self.seat(viewer)) {
            state.mine = false;
            state.input_generation = None;
            state.can_resume = false;
        }
        state
    }

    async fn call(
        &self,
        request: Request,
        viewer: Option<&Viewer>,
    ) -> Result<CanvasAnswer, &'static str> {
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
            .map_err(|_| "busy")?;
        let abandoned = self.end.clone().drop_guard();
        let value = timeout(Duration::from_secs(56), wait)
            .await
            .map_err(|_| "outcome_unknown")?;
        abandoned.disarm();
        value.map_err(|_| "outcome_unknown")
    }

    pub(super) async fn tool(&self, request: &str, tool: Tool) -> Result<Reply, &'static str> {
        match self
            .call(
                Request::Agent {
                    request: request.to_owned(),
                    tool,
                },
                None,
            )
            .await?
        {
            CanvasAnswer::DesktopTool { result } => Ok(result),
            _ => Err("outcome_unknown"),
        }
    }

    pub(super) async fn owner(
        &self,
        viewer: &Viewer,
        intent: Intent,
    ) -> Result<State, &'static str> {
        let answer = self
            .call(
                Request::Owner {
                    seat: self.seat(viewer),
                    intent,
                },
                Some(viewer),
            )
            .await?;
        match answer {
            CanvasAnswer::Desktop { mut state } if viewer.live() && state.is_valid() => {
                state.computer = Some(self.computer.clone());
                Ok(state)
            }
            _ => Err("refused"),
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
    channel: Weak<Channel>,
    host: Weak<Host>,
    local: Uuid,
) {
    let _closed = end.clone().drop_guard();
    let mut reason = "target_gone";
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
                let Some(host) = host.upgrade() else { break };
                let caller = lock(&host.run).as_ref()
                    .filter(|run| run.route.as_ref().is_some_and(|r| r.local == local))
                    .map(|run| run.program);
                if caller.is_some_and(|program| !program.live()) { break; }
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
                    Update::Changed { mut state, seat } => {
                        let (Some(channel), Some(host)) = (channel.upgrade(), host.upgrade()) else { break };
                        let mut held = lock(&host.run);
                        let Some(run) = held.as_mut().filter(|r| Arc::ptr_eq(&r.channel, &channel)) else { continue };
                        let Some(route) = run.route.as_mut().filter(|r| r.local == local) else { continue };
                        if state.run.as_deref() != Some(&run.id) || !state.is_valid()
                            || state.mine && seat.is_none()
                            || !state.controls.is_empty() || state.choice.is_some() || state.target.is_some() { break; }
                        if state.revision <= run.state.revision { continue; }
                        if state.phase != Phase::Live || state.generation != run.state.generation {
                            channel.live.clear();
                        }
                        state.computer = Some(route.computer.clone());
                        route.holder = seat;
                        run.state = *state;
                        channel.changed();
                    }
                    Update::Ended { reason: remote } => {
                        reason = match remote.as_str() {
                            "released" => "released",
                            "stopped" => "stopped",
                            "refused" => "refused",
                            "outcome_unknown" => "outcome_unknown",
                            _ => "target_gone",
                        };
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
    if let (Some(channel), Some(host)) = (channel.upgrade(), host.upgrade()) {
        let session = Session {
            host: Desktop(host),
            channel,
        };
        if let Some(route) = session.route().filter(|r| r.local == local) {
            session.stop(Some(&route.run.to_string()), reason);
        }
    }
}

impl Session {
    pub(super) fn route(&self) -> Option<Route> {
        let held = lock(&self.host.0.run);
        let run = held.as_ref().filter(|r| self.same(r))?;
        run.route.clone()
    }

    pub(crate) async fn owner(&self, viewer: Viewer, intent: Intent) -> CanvasAnswer {
        let live_read = matches!(intent, Intent::LiveRead { .. });
        if let Intent::LiveRead {
            run, generation, ..
        }
        | Intent::LiveAct {
            run, generation, ..
        } = &intent
        {
            self.channel.live.replace_turn(&viewer, run, *generation);
        }
        let result = if self.closed() || self.shared() || !viewer.live() || !intent.is_valid() {
            Err("refused")
        } else {
            match intent {
                Intent::State {} => Ok(CanvasAnswer::Desktop {
                    state: self.state(&viewer),
                }),
                Intent::LiveReady {} | Intent::LiveChoose { .. } => {
                    self.live_model(&viewer, intent).await
                }
                Intent::LiveWindow { pid, window } => {
                    if matches!(viewer, Viewer::Local) && cfg!(target_os = "macos") {
                        self.open_live(pid, window)
                            .await
                            .map(|()| CanvasAnswer::Desktop {
                                state: self.state(&viewer),
                            })
                    } else {
                        Err("refused")
                    }
                }
                _ => match self.route() {
                    None => Ok(self.native_owner(viewer.clone(), intent).await),
                    Some(route) => route.owner(&viewer, intent).await.and_then(|mut state| {
                        if state.run.is_some() {
                            let active = self.state(&viewer);
                            if active.run != state.run || active.generation > state.generation {
                                return Err("stale_view");
                            }
                            state.revision = active.revision;
                        }
                        Ok(CanvasAnswer::Desktop { state })
                    }),
                },
            }
        };
        if self.closed() || self.shared() || !viewer.live() {
            return CanvasAnswer::Desktop {
                state: State::default(),
            };
        }
        let answer = result.unwrap_or_else(|code| {
            let mut state = self.state(&viewer);
            state.result = Some(code.into());
            CanvasAnswer::Desktop { state }
        });
        if live_read && let CanvasAnswer::Desktop { state } = &answer {
            self.channel.live.offer(&viewer, state);
        }
        answer
    }
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
