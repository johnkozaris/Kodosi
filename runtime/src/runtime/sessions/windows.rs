//! What agents do with the windows of other computers. Everybody who looks at a session hears that
//! something changed there. What it is, its computer tells the owner who asks.

use tokio::time::Duration;
use uuid::Uuid;

use super::views::View;
use crate::runtime::Runtime;
use crate::{
    canvas::{CanvasAnswer, CanvasRequest},
    desktop::{DesktopIntent, DesktopState},
    terminal::Board as _,
};

const AGAIN: Duration = Duration::from_secs(1);

/// The window that a session on another computer uses.
#[derive(Default)]
pub(in crate::runtime) struct Window {
    /// What its computer said last.
    pub(in crate::runtime) state: Option<Box<DesktopState>>,
    /// The change up to which that holds.
    known: Option<u64>,
    /// The question whose answer is on its way.
    asked: Option<Uuid>,
}

impl Runtime {
    /// Over a new connection this device is another viewer to that computer, which has to say anew what
    /// it may do. Until then its last words stay.
    pub(in crate::runtime) fn follow_window_anew(&mut self, id: Uuid) {
        if let Some(remote) = self.remotes.get_mut(id) {
            (remote.window.known, remote.window.asked) = (None, None);
            self.follow_window(id);
        }
    }

    /// Asks what changed about the window of a session, one question at a time.
    pub(in crate::runtime) fn follow_window(&mut self, id: Uuid) {
        let session = self.views.get(id).and_then(View::streaming).cloned();
        let known = self.remotes.get(id);
        let mine = known.is_some_and(|remote| self.owns(&remote.listed));
        let Some(remote) = self.remotes.get_mut(id) else {
            return;
        };
        let changed = remote.record.window_changes;
        if changed.is_none() {
            remote.window = Window::default();
        }
        let due = remote.window.asked.is_none() && remote.window.known < changed;
        let Some(session) = session.filter(|_| mine && due) else {
            return;
        };
        let question = Uuid::now_v7();
        remote.window.asked = Some(question);
        let asking = async move {
            let request = CanvasRequest::Desktop {
                intent: DesktopIntent::State {},
            };
            match session.ask(request).await {
                Ok(CanvasAnswer::Desktop { state }) if state.revision >= changed => Some(state),
                _ => {
                    tokio::time::sleep(AGAIN).await;
                    None
                }
            }
        };
        self.spawn_for_person(asking, move |runtime, state| {
            let remote = runtime.remotes.get_mut(id);
            let Some(remote) = remote.filter(|remote| remote.window.asked == Some(question)) else {
                return;
            };
            remote.window.asked = None;
            if let Some(state) = state {
                runtime.window_answered(id, &state);
            }
            runtime.follow_window(id);
        });
    }

    /// Takes over what a computer answered about a window, so that the list has it before the answer
    /// goes out.
    pub(in crate::runtime) fn window_answered(&mut self, id: Uuid, state: &DesktopState) {
        if let Some(remote) = self.remotes.get_mut(id)
            && remote.record.window_changes.is_some()
            && state.run.is_some()
            && state.revision >= remote.window.known
        {
            remote.window.known = state.revision;
            remote.window.state = Some(Box::new(state.clone().listed()));
        }
        self.publish_catalog();
    }
}
