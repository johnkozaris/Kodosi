use std::{future::pending, sync::Arc};

use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CGPoint, CGRect};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use screen::link::{self, Access, Away, Notice, Sources, Window, WindowId};
use stream::viewer::Input;
use tokio::sync::{mpsc, oneshot};

use super::{
    app,
    capture::Capture,
    clipboard, hand,
    power::{self, Assertion},
    raise,
    sources::{self, Content},
};
use crate::{
    common::{Frames, Permitted},
    copies::Copying,
    session::{Desktop, Event},
};

pub(super) fn print_access() {
    use std::io::Write as _;

    let current = access();
    drop(writeln!(
        std::io::stdout().lock(),
        "{{\"screen\":{},\"input\":{}}}",
        current.screen,
        current.input
    ));
}

pub(super) struct Mac {
    events: mpsc::UnboundedSender<Event>,
    listing: Option<oneshot::Receiver<Option<Content>>>,
    /// The list on its way is older than the last look.
    outdated: bool,
    content: Option<Content>,
    sources: Sources,
    copying: Option<Copying>,
    _woken: Option<Assertion>,
}

impl Mac {
    pub(super) fn new(events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            events,
            listing: None,
            outdated: false,
            content: None,
            sources: Sources::default(),
            copying: None,
            _woken: None,
        }
    }
}

impl Desktop for Mac {
    type Capture = Capture;
    type Place = CGRect;

    fn access(&self) -> Access {
        access()
    }

    fn away(&self) -> Option<Away> {
        power::session_away()
    }

    fn asleep(&self) -> bool {
        power::display_asleep()
    }

    fn wake(&mut self) {
        self._woken = None;
        self._woken = Assertion::someone_is_active();
    }

    fn busy(&self) -> bool {
        hand::busy()
    }

    async fn look(&mut self, away: bool) {
        if away || !access().screen {
            self.listing = None;
            self.outdated = false;
            self.content = None;
            self.sources = Sources::default();
        } else if self.listing.is_some() {
            self.outdated = true;
        } else {
            self.listing = Some(Content::request());
        }
    }

    async fn news(&mut self) {
        let Some(listing) = &mut self.listing else {
            return pending().await;
        };
        let content = listing.await.ok().flatten();
        self.listing = std::mem::take(&mut self.outdated).then(Content::request);
        if let Some(content) = content {
            self.sources = content.sources();
            self.content = Some(content);
        }
    }

    fn sources(&self) -> Option<&Sources> {
        (self.content.is_some() || !access().screen).then_some(&self.sources)
    }

    fn permitted(&self) -> Permitted {
        Box::new(|| power::session_away().is_none() && CGPreflightScreenCaptureAccess())
    }

    async fn start(
        &mut self,
        request: link::Capture,
        window: Option<&Window>,
        frames: Arc<Frames>,
    ) -> Result<Capture, String> {
        let content = self
            .content
            .as_ref()
            .ok_or("Kodosi Screen has not listed the screens yet")?;
        let window = window.map(Window::identity);
        let capture = Capture::start(content, request, window, frames).await?;
        app::point(Some((request.source, request.generation)));
        Ok(capture)
    }

    async fn update(
        &mut self,
        capture: &mut Capture,
        request: link::Capture,
        _: Option<&Window>,
    ) -> Result<bool, String> {
        capture.update(request).await.map(|()| true)
    }

    async fn stop(&mut self, capture: Capture) {
        app::point(None);
        capture.stop().await;
    }

    async fn reach(
        &mut self,
        capture: &mut Capture,
        input: &Input,
        alone: bool,
        raised: bool,
    ) -> Option<CGRect> {
        let hands = &mut capture.hands;
        let Some(window) = hands.window else {
            return sources::bounds(capture.frames.source);
        };
        let target = sources::current(window)?;
        if alone {
            return only(target, input).await.then_some(target.bounds);
        }
        // The app that got the press gets the rest of it, also outside the window.
        if input.releases() || hands.drags(input) {
            return Some(target.bounds);
        }
        let over = over(target, input).await?;
        if over.owner != target.owner {
            return None;
        }
        if over.id != target.id && !over.floats() && hands.attached != Some(over.id) {
            if !raised {
                return None;
            }
            // A sheet, a popover or a list is a window of its own, and stays over the window
            // that it belongs to.
            hands.attached = Some(over.id);
        }
        Some(target.bounds)
    }

    async fn raise(&mut self, window: WindowId) -> bool {
        raise::activate(window).await
    }

    async fn play(&mut self, capture: &mut Capture, input: Input, at: CGRect, alone: bool) -> bool {
        capture.hands.play(&input, at, alone)
    }

    async fn let_go(&mut self, capture: &mut Capture) {
        capture.hands.let_go();
    }

    async fn listen(&mut self, on: bool, target: Option<WindowId>) {
        // Without Accessibility, macOS asks for Input Monitoring when a tap hears keys.
        app::listen((on && access().input).then_some(target));
    }

    async fn holds(&mut self, target: WindowId) -> bool {
        sources::current(target).is_some() && app::listening().await
    }

    async fn copies(&mut self, reading: Option<u64>) {
        self.copying = reading.map(|reading| Copying::start(reading, self.events.clone()));
    }

    async fn put(&mut self, text: String) -> bool {
        clipboard::put(&text)
    }

    fn notice(&mut self, notice: Option<Notice>) {
        app::notice(notice);
    }

    fn ask(&mut self) {
        let access = access();
        if !access.screen {
            CGRequestScreenCaptureAccess();
        } else if !access.input {
            ask_control();
        }
    }
}

fn point(window: &sources::Placed, x: f64, y: f64) -> CGPoint {
    CGPoint::new(window.bounds.origin.x + x, window.bounds.origin.y + y)
}

/// The window that this input reaches now: the one under the pointer, or the front one for keys.
async fn over(target: sources::Placed, input: &Input) -> Option<sources::Placed> {
    match input {
        Input::Mouse { x, y, .. } => {
            sources::placed_window(app::window_under(point(&target, *x, *y)).await?)
        }
        Input::Key { .. } | Input::Text { .. } => sources::front_window(),
    }
}

/// An agent holds only its window. The menus and sheets over it are not part of that.
async fn only(target: sources::Placed, input: &Input) -> bool {
    let Input::Mouse { x, y, .. } = input else {
        return raise::focused(target).await;
    };
    let at = point(&target, *x, *y);
    sources::contains(target.bounds, at) && app::window_under(at).await == Some(target.id)
}

fn ask_control() {
    // SAFETY: `kAXTrustedCheckOptionPrompt` is a static system constant, and `options` is a valid CFDictionary.
    unsafe {
        let key: &CFString = kAXTrustedCheckOptionPrompt;
        let value = CFBoolean::new(true);
        let options = CFDictionary::from_slices(&[key], &[value]);
        AXIsProcessTrustedWithOptions(Some(options.as_opaque()));
    }
}

fn access() -> Access {
    Access {
        screen: CGPreflightScreenCaptureAccess(),
        // SAFETY: `AXIsProcessTrusted` takes no arguments and queries this process's Accessibility grant.
        input: unsafe { AXIsProcessTrusted() },
    }
}
