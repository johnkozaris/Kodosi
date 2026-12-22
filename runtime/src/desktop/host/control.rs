//! The control of a window as it goes from the agent to a person and back, and how it ends.

use super::*;

pub(super) const HANDOFF_FRESH: Duration = Duration::from_secs(3);

impl Session {
    pub(super) async fn begin(
        &self,
        binding: &Binding,
        generation: u64,
        cancel: CancellationToken,
        refresh: bool,
        director: Option<Viewer>,
    ) -> Result<(), &'static str> {
        binding
            .fence(generation, None)
            .await
            .map_err(|_| "target_gone")?;
        let open = Open {
            version: VERSION,
            window: Window {
                pid: binding.target.pid,
                id: binding.target.native,
            },
            generation: Uuid::now_v7().simple().to_string(),
            directed: director.is_some(),
        };
        let start = async {
            let (stream, app) = local_host::desktop::connect(
                &self.host.0.root,
                #[cfg(target_os = "linux")]
                binding.listing.login.as_deref().ok_or("unsupported")?,
            )
            .await
            .ok_or("unsupported")?;
            {
                let mut held = lock(&self.host.0.run);
                let target = held
                    .as_mut()
                    .filter(|r| {
                        self.same(r) && !cancel.is_cancelled() && r.state.generation == generation
                    })
                    .and_then(|r| r.target.as_mut())
                    .ok_or("refused")?;
                if target.app.is_some_and(|original| original != app)
                    || target.process == app
                    || target.source().is_none()
                {
                    return Err("refused");
                }
                target.app = Some(app);
            }
            let mut client = Client::open(stream, open)
                .await
                .map_err(|code| match code {
                    Failure::Refused => "permission_required",
                    Failure::TargetGone => "target_gone",
                    _ => "unsupported",
                })?;
            let fresh = if refresh {
                match client
                    .call(Operation::Inspect {
                        find: None,
                        image: false,
                    })
                    .await
                {
                    Ok(Outcome::Observed { observation }) => Some(observation),
                    Ok(Outcome::Failed {
                        code: Failure::TargetGone,
                    }) => return Err("target_gone"),
                    _ => return Err("refused"),
                }
            } else {
                None
            };
            Ok((client, fresh))
        };
        let (client, fresh) = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err("refused"),
            result = timeout(CALL,start) => result.map_err(|_|"unsupported")??,
        };
        *self.host.0.worker.lock().await = Some(client);
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| self.same(r) && r.state.generation == generation && !cancel.is_cancelled())
            .ok_or("refused")?;
        let source = run
            .target
            .as_ref()
            .and_then(Target::source)
            .ok_or("target_gone")?;
        if run.expired() {
            return Err("target_gone");
        }
        if let Some(owner) = director {
            if !owner.present(&binding.listing.current.borrow().watchers) || self.shared() {
                return Err("refused");
            }
            run.state.phase = Phase::Live;
            run.owner = Some(owner);
        } else {
            run.state.phase = Phase::Agent;
        }
        if let Some(observation) = fresh {
            run.remember(&observation, &source);
            run.handoff = Some((Instant::now(), observation));
            run.state.activity = Some(Activity::Inspect);
            run.state.result = Some("observed".into());
        }
        run.changed();
        Ok(())
    }

    pub(super) fn monitor(&self, id: &str, binding: &Binding) {
        let session = self.clone();
        let id = id.to_owned();
        let mut catalog = binding.listing.current.clone();
        let (mut interruption, mut physical) = {
            let current = catalog.borrow_and_update();
            (current.interruption, current.physical)
        };
        let mut watchable = self.host.0.screen.watchable();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut checked = Instant::now();
            loop {
                tokio::select! {
                    result = catalog.changed() => if result.is_err() {
                        let reason = if catalog.borrow().stopped { "stopped" } else { "target_gone" };
                        session.stop(Some(&id),reason);
                        break
                    },
                    result = watchable.changed() => if result.is_err() { session.stop(Some(&id),"refused"); break },
                    _ = tick.tick() => {}
                }
                let (interrupted, local, obstructed, last_input, watchers, stopped) = {
                    let current = catalog.borrow_and_update();
                    (
                        current.interruption,
                        current.physical,
                        current.obstructed,
                        current.last_input,
                        current.watchers.clone(),
                        current.stopped,
                    )
                };
                if stopped {
                    session.stop(Some(&id), "stopped");
                    break;
                }
                let touched = local != physical;
                physical = local;
                let pause = {
                    let mut held = lock(&session.host.0.run);
                    let Some(run) = held.as_mut().filter(|r| {
                        session.same(r) && r.id == id && r.state.phase != Phase::Stopping
                    }) else {
                        break;
                    };
                    let Some(target) = &run.target else { break };
                    let source = target.source();
                    if run.state.phase == Phase::Human
                        && let Some(at) = last_input
                    {
                        run.active = run.active.max(at.into());
                    }
                    let watchable = session.watchable();
                    if run.expired()
                        || source.is_none()
                        || run.program == Caller::Peer && !watchable
                    {
                        drop(held);
                        session.stop(
                            Some(&id),
                            if source.is_none() {
                                "target_gone"
                            } else {
                                "refused"
                            },
                        );
                        break;
                    }
                    if run.presence(&watchers) || run.state.watchable != watchable {
                        run.state.watchable = watchable;
                        run.changed();
                    }
                    if run
                        .handoff
                        .as_ref()
                        .is_some_and(|(at, _)| at.elapsed() > HANDOFF_FRESH)
                    {
                        run.handoff = None;
                    }
                    if run
                        .live_controls
                        .as_ref()
                        .is_some_and(live::Proposal::expired)
                    {
                        run.live_controls = None;
                        run.channel.live.clear();
                    }
                    if run.geometry.is_some() && source.as_ref().map(geometry) != run.geometry {
                        run.invalidate();
                    }
                    let lost = run.owner.as_ref().is_some_and(|v| {
                        !v.present(&watchers) || !watchable && matches!(v, Viewer::Remote { .. })
                    });
                    if interrupted != interruption
                        && matches!(run.state.phase, Phase::Human | Phase::Live)
                        && matches!(run.owner, Some(Viewer::Local))
                    {
                        if run.state.phase == Phase::Live {
                            run.channel.live.clear();
                            run.clear_view();
                            run.state.result = Some("interrupted".into());
                            run.changed();
                        }
                        run.active = Instant::now();
                        interruption = interrupted;
                    }
                    let pause = lost || interrupted != interruption;
                    if !pause
                        && run.state.phase == Phase::Agent
                        && !run.inflight
                        && run.geometry.is_some()
                    {
                        let interval = match run.active.elapsed().as_secs() {
                            0..=10 => 1,
                            11..=60 => 2,
                            _ => 5,
                        };
                        if checked.max(run.active).elapsed() >= Duration::from_secs(interval) {
                            checked = Instant::now();
                            session.check_view(run);
                        }
                    }
                    pause.then_some(run.state.generation)
                };
                let newly_obstructed = interrupted != interruption && obstructed;
                interruption = interrupted;
                if let Some(epoch) = pause {
                    session
                        .interrupt(&id, epoch, touched, newly_obstructed)
                        .await;
                }
            }
        });
    }

    fn check_view(&self, run: &WindowRun) {
        let session = self.clone();
        let id = run.id.clone();
        let generation = run.state.generation;
        let cancel = run.cancellation.clone();
        tokio::spawn(async move {
            let Ok(mut worker) = session.host.0.worker.try_lock() else {
                return;
            };
            let Some(client) = worker.as_mut() else {
                return;
            };
            if cancel.is_cancelled()
                || !lock(&session.host.0.run).as_ref().is_some_and(|r| {
                    r.id == id && !r.inflight && r.geometry.is_some() && !r.expired()
                })
            {
                return;
            }
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                result = timeout(CALL, client.check()) => result.unwrap_or(Err(Failure::OutcomeUnknown)),
            };
            match result {
                Ok(()) => {}
                Err(Failure::StaleView) => {
                    let mut held = lock(&session.host.0.run);
                    if let Some(run) = held
                        .as_mut()
                        .filter(|r| r.id == id && !cancel.is_cancelled() && r.geometry.is_some())
                    {
                        run.invalidate();
                    }
                }
                Err(Failure::TargetGone) => session.stop_transition(&id, generation, "target_gone"),
                Err(_) => session.stop_transition(&id, generation, "outcome_unknown"),
            }
        });
    }

    pub(super) async fn interrupt(&self, id: &str, epoch: u64, physical: bool, obstructed: bool) {
        if physical {
            if self.channel.origin.is_some() {
                // The person at a routed destination has no session UI to hand control back.
                // Never give that decision to a spectator on the originating computer.
                self.stop(Some(id), "stopped");
            } else {
                let _ = self
                    .change(id, epoch, Phase::Human, Some(Viewer::Local))
                    .await;
            }
        } else if self.change(id, epoch, Phase::Paused, None).await.is_ok() && obstructed {
            let mut held = lock(&self.host.0.run);
            if let Some(run) = held.as_mut().filter(|r| {
                self.same(r)
                    && r.id == id
                    && r.state.phase == Phase::Paused
                    && r.state.generation == epoch + 1
            }) {
                run.state.result = Some("obstructed".into());
                run.changed();
            }
        }
    }

    pub(super) async fn change(
        &self,
        id: &str,
        epoch: u64,
        next: Phase,
        viewer: Option<Viewer>,
    ) -> Result<(), &'static str> {
        let (binding, generation) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| self.same(r) && r.id == id && r.state.generation == epoch)
                .ok_or("stale_view")?;
            if !Viewer::may_change(run.state.phase, run.owner.as_ref(), next, viewer.as_ref())
                || run.expired()
                || self.closed()
                || self.shared()
                || next == Phase::Agent && run.program == Caller::Takeover
                || viewer.as_ref().is_some_and(|v| !v.live())
            {
                return Err("refused");
            }
            let binding = run.target.as_ref().ok_or("target_gone")?.binding.clone();
            if matches!(next, Phase::Human | Phase::Live)
                && let Some(viewer) = &viewer
                && !viewer.present(&binding.listing.current.borrow().watchers)
            {
                return Err("stale_view");
            }
            run.retire(Phase::Pausing);
            if next == Phase::Human {
                run.owner.clone_from(&viewer);
            }
            (binding, run.state.generation)
        };
        let abandoned = DropGuard::new((), |()| {
            self.stop_transition(id, generation, "outcome_unknown");
        });
        let _transition = self.host.0.transitions.lock().await;
        if !self.host.drain().await {
            self.stop(Some(id), "outcome_unknown");
            return Err("outcome_unknown");
        }
        let cancel = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| r.id == id && r.state.generation == generation)
                .ok_or("refused")?;
            run.cancellation = CancellationToken::new();
            run.inflight = false;
            run.active = Instant::now();
            run.cancellation.clone()
        };
        if matches!(next, Phase::Agent | Phase::Live) {
            let result = self
                .begin(
                    &binding,
                    generation,
                    cancel,
                    next == Phase::Agent,
                    if next == Phase::Live { viewer } else { None },
                )
                .await;
            DropGuard::dismiss(abandoned);
            if let Err(code) = result {
                self.stop_transition(id, generation, code);
            }
            return result;
        }
        let writer = viewer
            .as_ref()
            .filter(|_| next == Phase::Human)
            .and_then(Viewer::seat);
        if binding.fence(generation, writer).await.is_err() {
            self.stop(Some(id), "outcome_unknown");
            return Err("outcome_unknown");
        }
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| {
                r.id == id && !cancel.is_cancelled() && viewer.as_ref().is_none_or(Viewer::live)
            })
            .ok_or("refused")?;
        run.owner = viewer;
        run.state.phase = next;
        run.presence(&binding.listing.current.borrow().watchers);
        run.changed();
        DropGuard::dismiss(abandoned);
        Ok(())
    }

    pub(super) fn stop(&self, id: Option<&str>, reason: &'static str) -> Option<CancellationToken> {
        self.stop_at(id, None, reason)
    }

    pub(super) fn stop_transition(&self, id: &str, generation: u64, reason: &'static str) {
        self.stop_at(Some(id), Some(generation), reason);
    }

    pub(super) fn stop_at(
        &self,
        id: Option<&str>,
        generation: Option<u64>,
        reason: &'static str,
    ) -> Option<CancellationToken> {
        let mut held = lock(&self.host.0.run);
        let run = held.as_mut().filter(|r| {
            self.same(r)
                && id.is_none_or(|id| id == r.id)
                && generation.is_none_or(|g| g == r.state.generation)
        })?;
        let stopped = run.stopped.clone();
        if run.state.phase == Phase::Stopping && run.route.is_none() {
            return Some(stopped);
        }
        run.retire(Phase::Stopping);
        if let Some(route) = run.route.take() {
            route.end();
        }
        let binding = run.target.as_ref().map(|t| t.binding.clone());
        let host = self.host.clone();
        tokio::spawn(async move {
            let _transition = host.0.transitions.lock().await;
            let drained = host.drain().await;
            let released = match binding {
                Some(binding) => binding.end().await.is_ok(),
                None => true,
            };
            let mut held = lock(&host.0.run);
            if let Some(run) = held.take() {
                *lock(&run.channel.ended) = Some(
                    if drained && (released || matches!(reason, "target_gone" | "stopped")) {
                        reason
                    } else {
                        "outcome_unknown"
                    },
                );
                run.channel.revision.send_replace(None);
                run.stopped.cancel();
            }
        });
        Some(stopped)
    }
}
