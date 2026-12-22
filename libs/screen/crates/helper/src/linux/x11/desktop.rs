use std::sync::Arc;

use bytes::Bytes;
use screen::link::{
    self, Access, Away, Display, FromHelper, Notice, Source, Sources, Window, WindowId,
};
use stream::viewer::Input;
use tokio::sync::mpsc;

use super::{
    Monitor, Server,
    capture::{self, Capture, Wanted},
    desk::Desk,
};
use crate::{
    common::{Cursor, Frames, Permitted, Places},
    linux::{
        away::{Presence, Watch},
        hand::{Hand, Pending, placed},
        notice::Tray,
    },
    session::{Desktop, Event, Session},
};

pub(in crate::linux) async fn serve(
    say: mpsc::Sender<Bytes>,
    places: Places,
    server: Server,
    virtual_screen: bool,
) {
    let (events, hearing) = mpsc::unbounded_channel();
    let hand = Arc::<Hand>::default();
    let presence = (!virtual_screen).then(Presence::default);
    let opening = async {
        capture::check(server)?;
        Desk::open(server, events.clone(), Arc::clone(&hand), presence.clone()).await
    };
    let watching = async { Some(Watch::start(events.clone(), presence.clone()?).await) };
    let (desk, watch) = tokio::join!(opening, watching);
    let desk = match desk {
        Ok(desk) => desk,
        Err(problem) => {
            let failed = FromHelper::Failed {
                generation: None,
                problem,
            };
            return drop(say.send(link::json(&failed)).await);
        }
    };
    let desktop = X11 {
        server,
        places,
        events: events.clone(),
        desk,
        watch,
        tray: (!virtual_screen).then(|| Tray::start(events.clone(), true)),
        hand,
        monitors: Vec::new(),
        sources: Sources::default(),
        held: None,
    };
    Session::new(desktop, say, events).run(hearing).await;
}

struct X11 {
    server: Server,
    places: Places,
    events: mpsc::UnboundedSender<Event>,
    desk: Desk,
    /// A virtual screen has nobody at it who could lock it or has to know who watches.
    watch: Option<Watch>,
    tray: Option<Tray>,
    hand: Arc<Hand>,
    monitors: Vec<Monitor>,
    sources: Sources,
    held: Option<WindowId>,
}

impl X11 {
    fn wanted(&self, request: link::Capture, window: Option<&Window>) -> Result<Wanted, String> {
        let monitor = match (request.source, window) {
            (_, Some(window)) => Monitor {
                x: 0,
                y: 0,
                width: window.width as u16,
                height: window.height as u16,
            },
            (source, None) => self.monitor(source).ok_or("the display is gone")?,
        };
        Ok(Wanted {
            monitor,
            window: window.map(Window::identity),
            region: request.region,
            width: request.width,
            height: request.height,
        })
    }

    fn monitor(&self, source: Source) -> Option<Monitor> {
        let Source::Display { id } = source else {
            return None;
        };
        let index = usize::try_from(id.checked_sub(1)?).ok()?;
        self.monitors.get(index).copied()
    }
}

impl Desktop for X11 {
    type Capture = Capture;
    /// Where on the desktop the pointer goes.
    type Place = Option<(f64, f64)>;

    fn access(&self) -> Access {
        Access {
            screen: true,
            input: self.desk.takes_input,
        }
    }

    fn away(&self) -> Option<Away> {
        self.watch.as_ref().and_then(Watch::away)
    }

    fn wake(&mut self) {
        if let Some(watch) = &self.watch {
            watch.wake();
        }
    }

    fn busy(&self) -> bool {
        self.hand.busy()
    }

    async fn look(&mut self, away: bool) {
        if away {
            return;
        }
        let listed = self.desk.ask(|desk| (desk.monitors(), desk.windows()));
        let Some((monitors, windows)) = listed.await.filter(|(found, _)| !found.is_empty()) else {
            return;
        };
        let displays = (1..).zip(&monitors).map(|(id, monitor)| Display {
            id,
            width: f64::from(monitor.width),
            height: f64::from(monitor.height),
            scale: 1.0,
        });
        self.sources = Sources {
            displays: displays.collect(),
            windows,
        };
        self.monitors = monitors;
    }

    fn sources(&self) -> Option<&Sources> {
        Some(&self.sources)
    }

    fn permitted(&self) -> Permitted {
        let presence = self.watch.as_ref().map(|watch| watch.presence.clone());
        Box::new(move || presence.as_ref().and_then(Presence::away).is_none())
    }

    async fn start(
        &mut self,
        request: link::Capture,
        window: Option<&Window>,
        frames: Arc<Frames>,
    ) -> Result<Capture, String> {
        let wanted = self.wanted(request, window)?;
        if self.held.is_none() && wanted.window.is_some() {
            let window = wanted.window;
            let directed = self.desk.ask(move |desk| desk.direct(window, false)).await;
            directed
                .flatten()
                .ok_or("the X server cannot direct input to that window")?;
        }
        let cursor = Cursor::new(Arc::clone(&self.places), request.generation);
        let hand = Arc::clone(&self.hand);
        Capture::start(
            self.server,
            wanted,
            frames,
            cursor,
            self.events.clone(),
            hand,
        )
        .await
    }

    async fn update(
        &mut self,
        capture: &mut Capture,
        request: link::Capture,
        window: Option<&Window>,
    ) -> Result<bool, String> {
        let wanted = self.wanted(request, window)?;
        let goes_on = capture.accepts(wanted);
        if goes_on {
            capture.update(wanted);
        }
        Ok(goes_on)
    }

    async fn stop(&mut self, capture: Capture) {
        // Release held keys before waiting for the encoder thread.
        let held = self.held;
        self.desk
            .tell(move |desk| {
                desk.release();
                if held.is_none() {
                    desk.direct(None, false);
                }
            })
            .await;
        capture.stop().await;
        self.hand.forget_position();
    }

    fn redraw(&self, capture: &Capture) {
        capture.redraw();
    }

    async fn reach(
        &mut self,
        capture: &mut Capture,
        input: &Input,
        _: bool,
        _: bool,
    ) -> Option<Self::Place> {
        let Some(window) = capture.window else {
            let monitor = self.monitor(capture.frames.source)?;
            return Some(placed(input, monitor.origin()));
        };
        let input = input.clone();
        self.desk
            .ask(move |desk| desk.reach(window, &input))
            .await?
    }

    async fn raise(&mut self, window: WindowId) -> bool {
        let raised = self.desk.ask(move |desk| desk.raise(window)).await;
        raised.flatten().is_some()
    }

    async fn play(
        &mut self,
        capture: &mut Capture,
        input: Input,
        at: Self::Place,
        _: bool,
    ) -> bool {
        let pending = Pending::new(input, at, &capture.frames);
        if capture.window.is_some() {
            return self.desk.ask(move |desk| desk.take(&pending)).await == Some(true);
        }
        // A long text must not keep the session from hearing that it has to stop.
        self.desk
            .tell(move |desk| {
                desk.take(&pending);
            })
            .await;
        true
    }

    async fn let_go(&mut self, _: &mut Capture) {
        self.desk.tell(|desk| desk.release()).await;
    }

    async fn listen(&mut self, _: bool, target: Option<WindowId>) {
        if target != std::mem::replace(&mut self.held, target) {
            self.desk
                .tell(move |desk| {
                    desk.direct(target, true);
                })
                .await;
        }
    }

    async fn holds(&mut self, target: WindowId) -> bool {
        self.desk.ask(move |desk| desk.is_held(target)).await == Some(true)
    }

    async fn copies(&mut self, reading: Option<u64>) {
        self.desk
            .tell(move |desk| desk.follow_copies(reading))
            .await;
    }

    async fn put(&mut self, text: String) -> bool {
        let put = self.desk.ask(move |desk| desk.take_clipboard(text)).await;
        put == Some(true)
    }

    fn notice(&mut self, notice: Option<Notice>) {
        if let Some(tray) = &self.tray {
            tray.show(notice);
        }
    }

    async fn end(&mut self) {
        if let Some(tray) = &mut self.tray {
            tray.end().await;
        }
    }
}
