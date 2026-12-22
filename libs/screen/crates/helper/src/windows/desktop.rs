use std::sync::Arc;

use screen::link::{self, Access, Away, Notice, Source, Sources, Window, WindowId};
use stream::viewer::Input;
use tokio::sync::mpsc;

use super::{
    app::Shown,
    capture::Capture,
    hand::{self, Listening, Press},
    power,
    sources::{self, Placed, Screen},
};
use crate::{
    common::{Cursor, Frames, Permitted, Places},
    copies::Copying,
    session::{Desktop, Event},
};

pub(super) struct Windows {
    window: Shown,
    events: mpsc::UnboundedSender<Event>,
    places: Places,
    screens: Vec<Screen>,
    sources: Sources,
    next_window: u32,
    held: Option<WindowId>,
    pressed: mpsc::UnboundedSender<Press>,
    presses: mpsc::UnboundedReceiver<Press>,
    listening: Option<Listening>,
    copying: Option<Copying>,
}

impl Windows {
    pub(super) fn new(window: Shown, events: mpsc::UnboundedSender<Event>, places: Places) -> Self {
        let (pressed, presses) = mpsc::unbounded_channel();
        Self {
            window,
            events,
            places,
            screens: Vec::new(),
            sources: Sources::default(),
            next_window: 0,
            held: None,
            pressed,
            presses,
            listening: None,
            copying: None,
        }
    }

    fn screen(&self, source: Source) -> Option<&Screen> {
        let mut screens = self.screens.iter();
        screens.find(|screen| source == Source::Display { id: screen.id })
    }
}

impl Desktop for Windows {
    type Capture = Capture;
    type Place = Placed;

    fn access(&self) -> Access {
        Access {
            screen: true,
            input: true,
        }
    }

    fn away(&self) -> Option<Away> {
        power::session_away()
    }

    fn asleep(&self) -> bool {
        power::display_asleep()
    }

    fn wake(&mut self) {
        power::wake();
    }

    fn busy(&self) -> bool {
        hand::busy()
    }

    async fn look(&mut self, away: bool) {
        let screens = sources::screens();
        if !away && !screens.is_empty() {
            self.sources = sources::sources(&screens, &self.sources.windows, &mut self.next_window);
            self.screens = screens;
        }
    }

    async fn news(&mut self) {
        let press = self.presses.recv().await;
        if let (Some(press), Some(held)) = (press, self.held)
            && match press {
                Press::Key => sources::active(held),
                Press::Pointer(at) => sources::under(held, at),
            }
        {
            drop(self.events.send(Event::Interrupted));
        }
    }

    fn sources(&self) -> Option<&Sources> {
        (!self.screens.is_empty()).then_some(&self.sources)
    }

    fn permitted(&self) -> Permitted {
        Box::new(|| power::session_away().is_none())
    }

    async fn start(
        &mut self,
        request: link::Capture,
        window: Option<&Window>,
        frames: Arc<Frames>,
    ) -> Result<Capture, String> {
        // A window is taken with the graphics device of the first screen.
        let screen = match window {
            Some(_) => self.screens.first(),
            None => self.screen(request.source),
        };
        let device = screen.ok_or("the display is gone")?.device.clone();
        let window = window.map(|window| (window.identity(), window.scale));
        let cursor = Cursor::new(Arc::clone(&self.places), request.generation);
        let events = self.events.clone();
        Capture::start(device, window, request, frames, cursor, events).await
    }

    async fn update(
        &mut self,
        capture: &mut Capture,
        request: link::Capture,
        _: Option<&Window>,
    ) -> Result<bool, String> {
        capture.update(request);
        Ok(true)
    }

    async fn stop(&mut self, capture: Capture) {
        capture.stop().await;
    }

    async fn reach(
        &mut self,
        capture: &mut Capture,
        input: &Input,
        _: bool,
        _: bool,
    ) -> Option<Placed> {
        match capture.window {
            Some(window) => sources::window_input(window, input),
            None => Some(self.screen(capture.frames.source)?.placed),
        }
    }

    async fn raise(&mut self, window: WindowId) -> bool {
        sources::raise(window).is_some()
    }

    async fn play(&mut self, capture: &mut Capture, input: Input, at: Placed, _: bool) -> bool {
        capture.hands.play(&input, &at);
        true
    }

    async fn let_go(&mut self, capture: &mut Capture) {
        capture.hands.let_go();
    }

    async fn listen(&mut self, on: bool, target: Option<WindowId>) {
        self.held = target;
        if !on {
            self.listening = None;
        } else if self.listening.is_none() {
            self.listening = Listening::start(self.pressed.clone());
        }
    }

    async fn holds(&mut self, target: WindowId) -> bool {
        self.window.tracking && self.listening.is_some() && sources::handle(target).is_some()
    }

    async fn copies(&mut self, reading: Option<u64>) {
        self.copying = reading.map(|reading| Copying::start(reading, self.events.clone()));
    }

    async fn put(&mut self, text: String) -> bool {
        self.window.put_clipboard(&text)
    }

    fn notice(&mut self, notice: Option<Notice>) {
        self.window.notice(notice);
    }

    async fn end(&mut self) {
        self.window.notice(None);
    }
}
