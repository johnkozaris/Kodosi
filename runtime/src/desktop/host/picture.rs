//! The picture of the window for the people who look at it.

use super::*;

struct WindowStream {
    screen: screen::Pipe,
    markers: watch::Receiver<Option<Marker>>,
}

impl pipe::Viewed for WindowStream {
    async fn send(&self, message: Vec<u8>) -> bool {
        self.screen.send(&message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        tokio::select! {
            changed = self.markers.changed() => {
                changed.ok()?;
                let marker = self.markers.borrow_and_update();
                Some(stream::viewer::json(&serde_json::json!({"windowMark": *marker})).to_vec())
            }
            message = self.screen.receive() => message.map(Into::into),
        }
    }
}

impl Session {
    pub(crate) async fn watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        if let Some(route) = self.route() {
            let Some(network) = self.host.0.network.get() else {
                return Err(Text::plain("This window is not available."));
            };
            return route.watch(network, &owner, name).await;
        }
        self.native_watch(owner, person, name).await
    }

    pub(super) async fn native_watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        let unavailable = || Text::plain("This window is not available.");
        let viewer = owner.seat().ok_or_else(unavailable)?;
        let (id, binding, mut markers) = {
            let held = lock(&self.host.0.run);
            let run = held
                .as_ref()
                .filter(|r| {
                    self.same(r)
                        && !r.expired()
                        && !matches!(r.state.phase, Phase::Stopping | Phase::Starting)
                })
                .ok_or_else(unavailable)?;
            (
                run.id.clone(),
                run.target.as_ref().ok_or_else(unavailable)?.binding.clone(),
                run.markers.subscribe(),
            )
        };
        if !self.watchable() || !owner.live() || self.closed() || self.shared() {
            return Err(unavailable());
        }
        let session = self.clone();
        let writer = owner.clone();
        let stream = binding
            .watch(
                screen::Viewer {
                    id: viewer,
                    person,
                    name,
                    local: false,
                },
                move |generation| session.intervene(&id, &writer, generation),
            )
            .await
            .map_err(|_| unavailable())?;
        if !owner.live() || self.closed() || self.shared() {
            return Err(unavailable());
        }
        markers.mark_changed();
        Ok(pipe::carry(WindowStream {
            screen: stream,
            markers,
        }))
    }

    fn intervene(&self, id: &str, viewer: &Viewer, generation: u64) -> bool {
        if !viewer.live() || self.shared() || self.closed() || !self.watchable() {
            return false;
        }
        let held = lock(&self.host.0.run);
        let Some(run) = held.as_ref().filter(|run| {
            self.same(run)
                && run.id == id
                && run.input_generation(viewer) == Some(generation)
                && matches!(run.state.phase, Phase::Agent | Phase::Paused | Phase::Live)
        }) else {
            return false;
        };
        let session = self.clone();
        let id = run.id.clone();
        let current = run.state.generation;
        let viewer = viewer.clone();
        tokio::spawn(async move {
            let _ = session
                .change(&id, current, Phase::Human, Some(viewer))
                .await;
        });
        true
    }
}
