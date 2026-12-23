//! The owner who works in a window by voice or by pointing, in the place of the agent.

use super::{
    words::{FRESH, Proposal, rebind},
    *,
};
use crate::{
    agents::{
        Launcher,
        decisions::{Account, Decisions},
    },
    desktop::LiveControl,
};

#[derive(Default)]
pub(super) struct DecisionsContext {
    model: Mutex<Option<Arc<Decisions>>>,
    offered: Mutex<Option<Offered>>,
}

struct Offered {
    viewer: Viewer,
    run: String,
    generation: u64,
    at: Instant,
    words: String,
    controls: Vec<LiveControl>,
    superseded: CancellationToken,
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.superseded.cancel();
    }
}

impl DecisionsContext {
    pub(super) fn clear(&self) {
        lock(&self.offered).take();
    }

    pub(super) fn replace_turn(&self, viewer: &Viewer, run: &str, generation: u64) {
        lock(&self.offered)
            .take_if(|o| o.viewer.same(viewer) && o.run == run && o.generation == generation);
    }

    pub(super) fn offer(&self, viewer: &Viewer, state: &State) {
        if !state.mine || lock(&self.model).is_none() {
            return;
        }
        let mut held = lock(&self.offered);
        *held = state
            .run
            .as_ref()
            .zip(state.target.as_ref())
            .filter(|_| {
                state.phase == Phase::Live
                    && !state.controls.is_empty()
                    && state.choice.is_none()
                    && viewer.live()
            })
            .map(|(run, words)| Offered {
                viewer: viewer.clone(),
                run: run.clone(),
                generation: state.generation,
                at: Instant::now(),
                words: words.clone(),
                controls: state.controls.clone(),
                superseded: CancellationToken::new(),
            });
    }
}

impl WindowRun {
    pub(super) fn live_owner(&self, viewer: &Viewer, generation: u64) -> bool {
        self.state.phase == Phase::Live
            && self.state.generation == generation
            && self.owner.as_ref().is_some_and(|v| v.same(viewer))
            && self.target.as_ref().is_some_and(|target| {
                viewer.present(&target.binding.listing.current.borrow().watchers)
            })
    }

    pub(super) fn check_live_operation(
        &mut self,
        op: &Operation,
        source: &Source,
    ) -> Result<(), &'static str> {
        let offered = self.live_controls.take();
        match op {
            Operation::Inspect {
                find: None,
                image: false,
            } => Ok(()),
            Operation::Act {
                control,
                change,
                expect: None,
            } if self.geometry == Some(geometry(source))
                && offered.is_some_and(|proposal| {
                    !proposal.expired()
                        && proposal.change == *change
                        && proposal
                            .controls
                            .iter()
                            .any(|item| item.reference == *control && item.supports(change))
                }) =>
            {
                Ok(())
            }
            _ => Err("stale_view"),
        }
    }
}

impl Session {
    pub(crate) fn copilot(&self, launcher: &Arc<Launcher>, account: Option<Account>) {
        let mut model = lock(&self.channel.live.model);
        if model.as_ref().map(|m| &m.account) == account.as_ref() {
            return;
        }
        self.channel.live.clear();
        *model = account.map(|account| Arc::new(Decisions::new(launcher.clone(), account)));
    }

    async fn read_view(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
    ) -> Result<Observation, &'static str> {
        let request = Uuid::now_v7().to_string();
        let reply = self
            .execute(
                Writer::Live(viewer, generation),
                &request,
                id,
                Operation::Inspect {
                    find: None,
                    image: false,
                },
            )
            .await?;
        let Reply::Observed { observation, .. } = reply else {
            return Err("stale_view");
        };
        Ok(observation)
    }

    pub(super) async fn live_read(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
        words: Option<&str>,
        previous: Option<&LiveControl>,
    ) -> Result<State, &'static str> {
        let observation = self.read_view(viewer, id, generation).await?;
        let proposal =
            words.and_then(|words| Proposal::new(words, previous, &observation.controls));
        let mut held = lock(&self.host.0.run);
        let run = held
            .as_mut()
            .filter(|r| {
                self.same(r)
                    && r.id == id
                    && r.live_owner(viewer, generation)
                    && !r.inflight
                    && observation
                        .controls
                        .iter()
                        .all(|b| r.controls.contains_key(&b.reference))
            })
            .ok_or("stale_view")?;
        if words.is_none() {
            run.handoff = Some((Instant::now(), observation));
        }
        let mut state = self.visible(Some(run), viewer);
        if let Some(proposal) = &proposal {
            proposal.present(&mut state);
        }
        run.live_controls = proposal;
        Ok(state)
    }

    pub(super) async fn live_act(
        &self,
        viewer: &Viewer,
        id: &str,
        generation: u64,
        reference: String,
    ) -> Result<(), &'static str> {
        let (mut proposal, chosen, interruption) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|run| {
                    self.same(run)
                        && run.id == id
                        && run.live_owner(viewer, generation)
                        && !run.inflight
                })
                .ok_or("stale_view")?;
            let proposal = run.live_controls.take().ok_or("stale_view")?;
            let target = run.target.as_ref().ok_or("target_gone")?;
            if proposal.expired() || run.geometry != target.source().as_ref().map(geometry) {
                return Err("stale_view");
            }
            let item = proposal
                .controls
                .iter()
                .find(|c| c.reference == reference && c.supports(&proposal.change))
                .cloned()
                .ok_or("stale_view")?;
            let interruption = target.binding.listing.current.borrow().interruption;
            (proposal, item, interruption)
        };
        // A control can change meaning while the owner is speaking. Rebind
        // on the native host, without another network or model round trip.
        let observation = self.read_view(viewer, id, generation).await?;
        let current = rebind(&observation.controls, &chosen)?;
        let request = Uuid::now_v7().to_string();
        let action = Operation::Act {
            control: current.reference.clone(),
            change: proposal.change.clone(),
            expect: None,
        };
        {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| {
                    self.same(r)
                        && r.id == id
                        && r.live_owner(viewer, generation)
                        && !r.inflight
                        && r.controls.contains_key(&current.reference)
                        && r.target.as_ref().is_some_and(|t| {
                            t.binding.listing.current.borrow().interruption == interruption
                        })
                })
                .ok_or("stale_view")?;
            proposal.controls = vec![current];
            run.live_controls = Some(proposal);
        }
        self.execute(Writer::Live(viewer, generation), &request, id, action)
            .await?;
        Ok(())
    }

    pub(super) async fn live_model(
        &self,
        viewer: &Viewer,
        intent: Intent,
    ) -> Result<CanvasAnswer, &'static str> {
        if self.shared() || self.closed() || self.channel.origin.is_some() {
            return Err("refused");
        }
        let model = lock(&self.channel.live.model).clone();
        let current = |model: &Arc<Decisions>| {
            viewer.live()
                && !self.shared()
                && !self.closed()
                && lock(&self.channel.live.model)
                    .as_ref()
                    .is_some_and(|m| Arc::ptr_eq(m, model))
        };
        if matches!(intent, Intent::LiveReady {}) {
            let mut state = State::default();
            if let Some(model) = model {
                state.decisions = model.ready().await && current(&model);
            }
            return Ok(CanvasAnswer::Desktop { state });
        }
        let Intent::LiveChoose {
            run,
            generation,
            basis,
        } = intent
        else {
            return Err("refused");
        };
        let model = model.ok_or("unsupported")?;
        let (words, mut controls, expires, superseded) = {
            let mut held = lock(&self.channel.live.offered);
            let offer = held
                .as_mut()
                .filter(|o| {
                    o.viewer.same(viewer)
                        && o.run == run
                        && o.generation == generation
                        && o.controls.first().is_some_and(|c| c.reference == basis)
                        && o.at.elapsed() <= FRESH
                })
                .ok_or("stale_view")?;
            (
                std::mem::take(&mut offer.words),
                std::mem::take(&mut offer.controls),
                offer.at + FRESH,
                offer.superseded.clone(),
            )
        };
        // No client-supplied list of controls or inference prompt. Only the
        // latest owner observation may go to the current session's provider.
        let mut state = match self.route() {
            Some(route) => route.owner(viewer, Intent::State {}).await?,
            None => self.state(viewer),
        };
        if !state.mine
            || state.phase != Phase::Live
            || state.run.as_deref() != Some(&run)
            || state.generation != generation
            || !current(&model)
        {
            return Err("stale_view");
        }
        if controls.len() > 9 {
            let query = words.to_lowercase();
            controls.retain(|b| {
                b.label
                    .to_lowercase()
                    .split_whitespace()
                    .any(|s| s.len() > 2 && query.contains(s))
            });
        }
        if (1..=9).contains(&controls.len()) {
            let labels = controls.iter().map(|b| b.label.clone()).collect();
            let index = tokio::select! {
                biased;
                () = superseded.cancelled() => return Err("stale_view"),
                () = tokio::time::sleep_until(expires) => return Err("stale_view"),
                index = model.choose(words, labels) => index,
            };
            if !current(&model) || Instant::now() >= expires {
                return Err("stale_view");
            }
            state.choice = index
                .and_then(|i| controls.get(i))
                .map(|b| b.reference.clone());
        }
        Ok(CanvasAnswer::Desktop { state })
    }
}
