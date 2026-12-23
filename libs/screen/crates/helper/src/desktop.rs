//! What the session asks of each desktop, and what happens there by itself.

use std::sync::Arc;

use screen::link::{self, Access, Away, Notice, Sources, Window, WindowId};
use stream::viewer::Input;
use stream_encode::{Encoder, Output};

use crate::common::{Frames, Permitted};

/// What happens on the desktop by itself.
pub(crate) enum Event {
    /// The person at the computer stopped the session.
    Stopped,
    /// A lock, a display or a window is other than before.
    Changed,
    /// The person at the computer used the window that someone holds.
    Interrupted,
    /// This native window is gone.
    #[cfg(not(target_os = "macos"))]
    Closed(u64),
    Failed(Option<u64>, String),
    Copied {
        reading: u64,
        text: String,
    },
    #[cfg(target_os = "linux")]
    Redraw,
    /// Nothing on this desktop says who watches.
    #[cfg(target_os = "linux")]
    Unnoticed,
    /// The desktop left.
    #[cfg(target_os = "linux")]
    Gone(Option<String>),
}

/// What each desktop does in its own way.
pub(crate) trait Desktop {
    type Capture;
    /// Where an input lands.
    type Place;

    fn access(&self) -> Access;
    /// Whether the session is locked or another account is at the computer.
    fn away(&self) -> Option<Away>;
    fn asleep(&self) -> bool {
        false
    }
    fn wake(&mut self);

    /// Lists the screens and windows again, now or as news.
    async fn look(&mut self, away: bool);
    /// Waits for something that this desktop learns by itself, and takes it in.
    async fn news(&mut self) {
        std::future::pending().await
    }
    /// Nothing while a list is on its way.
    fn sources(&self) -> Option<&Sources>;

    /// Whether pictures may leave now. An encoder asks it from its own thread.
    fn permitted(&self) -> Permitted;
    fn encoder() -> fn(stream::Settings, Arc<dyn Output>) -> Encoder {
        Encoder::new
    }
    async fn start(
        &mut self,
        request: link::Capture,
        window: Option<&Window>,
        frames: Arc<Frames>,
    ) -> Result<Self::Capture, String>;
    /// Says whether the capture can go on with this request.
    async fn update(
        &mut self,
        capture: &mut Self::Capture,
        request: link::Capture,
        window: Option<&Window>,
    ) -> Result<bool, String>;
    async fn stop(&mut self, capture: Self::Capture);
    #[cfg(target_os = "linux")]
    fn redraw(&self, capture: &Self::Capture);

    /// `alone` leaves the menus and sheets over the window out. `raised` says that the window
    /// was just brought to the front.
    async fn reach(
        &mut self,
        capture: &mut Self::Capture,
        input: &Input,
        alone: bool,
        raised: bool,
    ) -> Option<Self::Place>;
    async fn raise(&mut self, window: WindowId) -> bool;
    /// Says whether the input was played.
    async fn play(
        &mut self,
        capture: &mut Self::Capture,
        input: Input,
        at: Self::Place,
        alone: bool,
    ) -> bool;
    async fn let_go(&mut self, capture: &mut Self::Capture);

    /// Hears the person at the computer from now on, for `target` if someone holds that window.
    async fn listen(&mut self, on: bool, target: Option<WindowId>);
    /// Whether the window is there and the person at the computer is heard over it.
    async fn holds(&mut self, target: WindowId) -> bool;

    /// Tells what is copied from now on, as this reading.
    async fn copies(&mut self, reading: Option<u64>);
    async fn put(&mut self, text: String) -> bool;

    fn notice(&mut self, notice: Option<Notice>);
    /// Asks the person at the computer for what is missing.
    fn ask(&mut self) {}
    async fn end(&mut self) {}
}
