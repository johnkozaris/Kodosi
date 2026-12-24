//! The picture of the window for the people who look at it.

use tokio::sync::watch;

use super::{Session, run::WindowRun, viewer::Viewer};
use crate::{
    canvas::{PipeEnds, pipe},
    desktop::{DesktopMarker as Marker, DesktopPhase as Phase},
    text::Text,
};

struct WindowStream {
    screen: screen::Pipe,
    session: Session,
    run: String,
    changes: watch::Receiver<Option<u64>>,
    shown: Option<Option<Marker>>,
}

impl pipe::Viewed for WindowStream {
    async fn send(&self, message: Vec<u8>) -> bool {
        self.screen.send(&message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        loop {
            tokio::select! {
                changed = self.changes.changed() => {
                    changed.ok()?;
                    let marker = self
                        .session
                        .held(|run| run.id == self.run, |run| run.state.marker.clone())?;
                    if self.shown.as_ref() != Some(&marker) {
                        let message = serde_json::json!({"windowMark": marker});
                        self.shown = Some(marker);
                        return Some(stream::viewer::json(&message).to_vec());
                    }
                }
                message = self.screen.receive() => return message.map(Into::into),
            }
        }
    }
}

fn unavailable() -> Text {
    Text::plain("This window is not available.")
}

impl Session {
    pub(crate) async fn watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        match self.route() {
            Some(route) => {
                let network = self.host.0.network.get().ok_or_else(unavailable)?;
                route.watch(network, &owner, name).await
            }
            None => self.native_watch(owner, person, name).await,
        }
    }

    pub(super) async fn native_watch(
        &self,
        owner: Viewer,
        person: String,
        name: String,
    ) -> Result<PipeEnds, Text> {
        let id = owner.seat().ok_or_else(unavailable)?;
        let shown = |run: &WindowRun| {
            !run.expired() && !matches!(run.state.phase, Phase::Stopping | Phase::Starting)
        };
        let window = self.held(shown, |run| {
            let target = run.target.as_ref()?;
            Some((run.id.clone(), target.binding.clone()))
        });
        let (run, binding) = window.flatten().ok_or_else(unavailable)?;
        let allowed = || owner.live() && self.open();
        if !self.watchable() || !allowed() {
            return Err(unavailable());
        }
        let viewer = screen::Viewer {
            id,
            person,
            name,
            local: false,
        };
        let intervene = {
            let (session, run, owner) = (self.clone(), run.clone(), owner.clone());
            move |generation| session.intervene(&run, &owner, generation)
        };
        let screen = binding
            .watch(viewer, intervene)
            .await
            .map_err(|_| unavailable())?;
        if !allowed() {
            return Err(unavailable());
        }
        let mut changes = self.subscribe();
        changes.mark_changed();
        Ok(pipe::carry(WindowStream {
            screen,
            session: self.clone(),
            run,
            changes,
            shown: None,
        }))
    }

    /// The owner touched the picture, so the control goes to that person.
    fn intervene(&self, run: &str, viewer: &Viewer, generation: u64) -> bool {
        if !viewer.live() || !self.open() || !self.watchable() {
            return false;
        }
        let may = |held: &WindowRun| {
            held.id == run
                && held.input_generation(viewer) == Some(generation)
                && matches!(held.state.phase, Phase::Agent | Phase::Paused | Phase::Live)
        };
        let Some(grant) = self.held(may, |run| run.grant()) else {
            return false;
        };
        let (session, viewer) = (self.clone(), viewer.clone());
        tokio::spawn(async move {
            let _ = session
                .change(&grant.run, grant.generation, Phase::Human, Some(viewer))
                .await;
        });
        true
    }
}
