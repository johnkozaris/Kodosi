//! What the helper does with what it hears, the same on each desktop: who may type, when a
//! capture runs, what is copied, and what the host knows.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;
use screen::link::{
    self, Access, Away, FromHelper, Notice, Source, Sources, ToHelper, Window, WindowId,
};
use stream::viewer::Input;
use stream_encode::{Encoder, Output};
use tokio::sync::mpsc;

use crate::common::{self, Frames, Permitted};

const LOOK_EVERY: Duration = Duration::from_secs(2);
const HOLD_EVERY: Duration = Duration::from_millis(50);
const RAISING: Duration = Duration::from_millis(300);
const RAISED_EVERY: Duration = Duration::from_millis(10);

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
    /// Whether the person at the computer used it within the last second.
    fn busy(&self) -> bool;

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

struct Running<C> {
    frames: Arc<Frames>,
    window: Option<WindowId>,
    native: C,
}

pub(crate) struct Session<D: Desktop> {
    desktop: D,
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    /// What the host knows.
    access: Access,
    away: Option<Away>,
    sources: Sources,
    /// The host waits for a fresh list.
    asked: bool,
    asleep: u8,
    watched: bool,
    bound: Option<WindowId>,
    writer: Option<u64>,
    capture: Option<Running<D::Capture>>,
    reading: u64,
    pasted: Option<String>,
}

impl<D: Desktop> Session<D> {
    pub(crate) fn new(
        desktop: D,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        Self {
            access: desktop.access(),
            away: desktop.away(),
            desktop,
            say,
            events,
            sources: Sources::default(),
            asked: false,
            asleep: 0,
            watched: false,
            bound: None,
            writer: None,
            capture: None,
            reading: 0,
            pasted: None,
        }
    }

    pub(crate) async fn run(mut self, mut events: mpsc::UnboundedReceiver<Event>) {
        self.tell(FromHelper::Hello {
            version: link::VERSION,
            encodable: Encoder::encodable(),
            largest: Encoder::largest(),
            access: self.access,
            away: self.away,
        })
        .await;
        let mut hearing = common::commands();
        let mut looking = common::every(LOOK_EVERY);
        let mut holding = common::every(HOLD_EVERY);
        loop {
            let goes_on = tokio::select! {
                // Input that waits here must not overtake the person who took the window back.
                biased;
                Some(event) = events.recv() => self.happened(event).await,
                said = hearing.recv() => match said {
                    Some(said) => self.hear(said).await,
                    None => false,
                },
                () = self.desktop.news() => {
                    self.tell_changes().await;
                    true
                }
                _ = looking.tick() => {
                    self.look().await;
                    true
                }
                _ = holding.tick(), if self.bound.is_some() => self.holds().await,
            };
            if !goes_on {
                break;
            }
        }
        self.stop().await;
        self.desktop.end().await;
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture(request) => {
                let bound = self.bound.map(|target| Source::Window { id: target.id });
                if bound.is_some_and(|bound| request.source != bound) {
                    return false;
                }
                if !self.available() {
                    self.look().await;
                } else if let Err(problem) = self.capture(request).await {
                    self.fail(Some(request.generation), problem).await;
                }
            }
            ToHelper::Stop => self.stop().await,
            ToHelper::Encoder { command } => {
                if let Some(capture) = &self.capture {
                    capture.frames.lock().encoder.command(&command);
                }
            }
            ToHelper::Input { input } => {
                if self.bound.is_none() {
                    self.play(input).await;
                }
            }
            ToHelper::WindowInput { serial, input } => {
                if self.writer == Some(serial) {
                    self.play(input).await;
                }
            }
            ToHelper::Fence {
                serial,
                target,
                writing,
            } => {
                let accepted = self.bind(target).await;
                self.writer = (accepted && writing && target.is_some()).then_some(serial);
                self.tell(FromHelper::Fenced { serial, accepted }).await;
                return accepted;
            }
            ToHelper::Notice { notice } => {
                let watched = notice.is_some();
                self.desktop.notice(notice);
                if watched != std::mem::replace(&mut self.watched, watched) {
                    self.asleep = 0;
                    if watched {
                        self.desktop.wake();
                    } else {
                        self.stop().await;
                    }
                    self.look().await;
                }
            }
            ToHelper::Paste { text } => self.paste(text).await,
            ToHelper::Ask => self.desktop.ask(),
            ToHelper::Look => {
                self.asked = true;
                self.look().await;
            }
            ToHelper::Quit => return false,
        }
        true
    }

    async fn happened(&mut self, event: Event) -> bool {
        match event {
            Event::Stopped => {
                self.writer = None;
                self.stop().await;
                self.desktop.notice(None);
                self.tell(FromHelper::Stopped).await;
            }
            Event::Changed => self.look().await,
            Event::Interrupted => {
                if self.bound.is_some() {
                    self.interrupt(FromHelper::Interrupted).await;
                }
            }
            #[cfg(not(target_os = "macos"))]
            Event::Closed(native) => {
                if self.bound.is_some_and(|target| target.native == native) {
                    return false;
                }
                let mut windows = self.sources.windows.iter();
                if windows.any(|window| window.native == native) {
                    self.look().await;
                }
            }
            Event::Failed(generation, problem) => {
                let running = self.capture.as_ref().map(|at| at.frames.generation);
                if generation.is_none() || generation == running {
                    self.fail(generation, problem).await;
                }
            }
            Event::Copied { reading, text } => {
                if reading == self.reading
                    && self.available()
                    && let Some(capture) = &self.capture
                    && self.pasted.as_ref() != Some(&text)
                {
                    let generation = capture.frames.generation;
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
            #[cfg(target_os = "linux")]
            Event::Redraw => {
                if let Some(capture) = &self.capture {
                    self.desktop.redraw(&capture.native);
                }
            }
            #[cfg(target_os = "linux")]
            Event::Unnoticed => self.tell(FromHelper::Unnoticed).await,
            #[cfg(target_os = "linux")]
            Event::Gone(problem) => {
                if let Some(problem) = problem {
                    self.tell(FromHelper::Failed {
                        generation: None,
                        problem,
                    })
                    .await;
                }
                return false;
            }
        }
        true
    }

    async fn look(&mut self) {
        let asleep = self.desktop.asleep();
        if asleep && self.watched {
            self.desktop.wake();
        }
        // A display that was just woken takes a moment.
        self.asleep = if asleep {
            self.asleep.saturating_add(1)
        } else {
            0
        };
        self.desktop.look(self.away_now().is_some()).await;
        self.tell_changes().await;
    }

    fn away_now(&self) -> Option<Away> {
        let asleep = (self.asleep > 1).then_some(Away::Asleep);
        self.desktop.away().or(asleep)
    }

    /// Tells the host what is other than it knows, and stops what that forbids.
    async fn tell_changes(&mut self) {
        let access = self.desktop.access();
        if access != std::mem::replace(&mut self.access, access) {
            if !access.input {
                self.writer = None;
                self.let_go().await;
            }
            if !access.screen {
                self.stop().await;
            }
            self.listen().await;
            if !self.asked {
                self.tell(FromHelper::Access { access }).await;
            }
        }
        let away = self.away_now();
        if away.is_none() {
            let Some(sources) = self.desktop.sources() else {
                return;
            };
            if self.asked || !same(sources, &self.sources) {
                self.sources = sources.clone();
                let sources = self.sources.clone();
                self.tell(FromHelper::Sources { sources }).await;
            }
        }
        if away != std::mem::replace(&mut self.away, away) {
            if away.is_some() {
                self.writer = None;
                self.stop().await;
            }
            self.tell(FromHelper::Away { away }).await;
        }
        if std::mem::take(&mut self.asked) {
            self.tell(FromHelper::Access { access }).await;
        }
    }

    fn available(&self) -> bool {
        self.away.is_none() && self.access.screen && self.desktop.away().is_none()
    }

    async fn capture(&mut self, request: link::Capture) -> Result<(), String> {
        let current = |at: &Running<_>| at.frames.matches(&request);
        if !self.capture.as_ref().is_some_and(current) {
            self.stop().await;
        }
        let (width, height, _) = self
            .sources
            .size(request.source)
            .ok_or("the screen or window is gone")?;
        // The host has another size on the way to it, and asks again.
        if !near(width, request.size.0) || !near(height, request.size.1) {
            return Ok(());
        }
        let window = match request.source {
            Source::Window { id } => self.sources.window(id).cloned(),
            Source::Display { .. } => None,
        };
        let window = window.as_ref();
        if let Some(capture) = &mut self.capture {
            capture.frames.lock().encoder.configure(request.settings);
            let native = &mut capture.native;
            if self.desktop.update(native, request, window).await? {
                return Ok(());
            }
            self.stop().await;
        }
        let frames = Frames::new(
            request,
            self.say.clone(),
            self.events.clone(),
            self.desktop.permitted(),
            D::encoder(),
        );
        let output = Arc::clone(&frames);
        self.capture = Some(Running {
            native: self.desktop.start(request, window, output).await?,
            window: window.map(Window::identity),
            frames,
        });
        if self.available() {
            self.listen().await;
            self.follow_copies().await;
        } else {
            self.stop().await;
            self.look().await;
        }
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(capture) = self.capture.take() {
            capture.frames.revoke();
            self.pasted = None;
            self.follow_copies().await;
            self.desktop.stop(capture.native).await;
            self.listen().await;
        }
    }

    async fn fail(&mut self, generation: Option<u64>, problem: String) {
        self.stop().await;
        self.tell(FromHelper::Failed {
            generation,
            problem,
        })
        .await;
        self.look().await;
    }

    async fn listen(&mut self) {
        let on = self.capture.is_some() || self.bound.is_some();
        self.desktop.listen(on, self.bound).await;
    }

    /// From now on only `target` takes input, and only from the one whom the host names.
    async fn bind(&mut self, target: Option<WindowId>) -> bool {
        self.let_go().await;
        self.writer = None;
        let earlier = std::mem::replace(&mut self.bound, target);
        self.listen().await;
        let Some(target) = target else {
            return true;
        };
        let mut windows = self.sources.windows.iter();
        self.access.input
            && earlier.is_none_or(|earlier| earlier == target)
            && windows.any(|window| window.identity() == target)
            && self.desktop.holds(target).await
            && self.available()
    }

    async fn holds(&mut self) -> bool {
        match self.bound {
            Some(target) => self.desktop.holds(target).await,
            None => true,
        }
    }

    async fn interrupt(&mut self, reason: FromHelper) {
        self.writer = None;
        self.let_go().await;
        self.tell(reason).await;
    }

    async fn let_go(&mut self) {
        if let Some(capture) = &mut self.capture {
            self.desktop.let_go(&mut capture.native).await;
        }
    }

    /// The person at the computer comes first, but what is held may always be let go.
    fn may_play(&self, input: &Input) -> bool {
        self.available() && self.access.input && (input.releases() || !self.desktop.busy())
    }

    /// Where the input lands. An action brings its window to the front first.
    async fn reach(&mut self, input: &Input) -> Option<D::Place> {
        let alone = self.bound.is_some();
        let mut raised = None;
        while self.may_play(input) {
            let capture = self.capture.as_mut()?;
            let native = &mut capture.native;
            let place = self
                .desktop
                .reach(native, input, alone, raised.is_some())
                .await;
            if place.is_some() {
                return place;
            }
            let at = match raised {
                Some(at) => at,
                None if input.takes_control() => {
                    let window = capture.window?;
                    self.desktop.raise(window).await.then(Instant::now)?
                }
                None => return None,
            };
            if at.elapsed() >= RAISING {
                return None;
            }
            raised = Some(at);
            tokio::time::sleep(RAISED_EVERY).await;
        }
        None
    }

    async fn play(&mut self, input: Input) {
        let hover = input.hover();
        let place = self.reach(&input).await;
        let may_play = self.may_play(&input);
        let alone = self.bound.is_some();
        let played = match (place, &mut self.capture) {
            (Some(at), Some(capture)) if may_play => {
                let native = &mut capture.native;
                self.desktop.play(native, input, at, alone).await
            }
            _ => false,
        };
        if played || hover {
            return;
        }
        if alone {
            self.interrupt(FromHelper::Obstructed).await;
        } else if may_play && self.capture.as_ref().is_some_and(|at| at.window.is_some()) {
            self.let_go().await;
        }
    }

    async fn paste(&mut self, text: String) {
        let [down, up] = common::paste_keys();
        if self.bound.is_none()
            && self.reach(&down).await.is_some()
            && self.may_play(&down)
            && self.desktop.put(text.clone()).await
        {
            self.pasted = Some(text);
            self.follow_copies().await;
            self.play(down).await;
            self.play(up).await;
        }
    }

    /// What someone copies on a watched screen goes to the host. What was read before the last
    /// paste, or in an earlier capture, does not.
    async fn follow_copies(&mut self) {
        self.reading += 1;
        let reads = self.capture.is_some() && self.bound.is_none();
        self.desktop.copies(reads.then_some(self.reading)).await;
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
    }
}

fn near(one: f64, other: f64) -> bool {
    (one - other).abs() < 0.001
}

/// Windows that only changed their order are the same.
fn same(sources: &Sources, known: &Sources) -> bool {
    fn by_id(sources: &Sources) -> Vec<&Window> {
        let mut windows: Vec<_> = sources.windows.iter().collect();
        windows.sort_unstable_by_key(|window| window.id);
        windows
    }
    sources.displays == known.displays
        && (sources.windows == known.windows || by_id(sources) == by_id(known))
}

#[cfg(test)]
mod tests {
    use stream::viewer::KeyAction;

    use super::*;

    const WIDE: f64 = 400.0;

    #[derive(Default)]
    struct Fake {
        away: Option<Away>,
        sources: Sources,
        played: Vec<Input>,
        reading: Option<u64>,
    }

    impl Desktop for Fake {
        type Capture = ();
        type Place = ();

        fn access(&self) -> Access {
            Access {
                screen: true,
                input: true,
            }
        }
        fn away(&self) -> Option<Away> {
            self.away
        }
        fn wake(&mut self) {}
        fn busy(&self) -> bool {
            false
        }
        async fn look(&mut self, _: bool) {}
        fn sources(&self) -> Option<&Sources> {
            Some(&self.sources)
        }
        fn permitted(&self) -> Permitted {
            Box::new(|| true)
        }
        async fn start(
            &mut self,
            _: link::Capture,
            _: Option<&Window>,
            _: Arc<Frames>,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn update(
            &mut self,
            (): &mut (),
            _: link::Capture,
            _: Option<&Window>,
        ) -> Result<bool, String> {
            Ok(true)
        }
        async fn stop(&mut self, (): ()) {}
        #[cfg(target_os = "linux")]
        fn redraw(&self, (): &()) {}
        async fn reach(&mut self, (): &mut (), _: &Input, _: bool, _: bool) -> Option<()> {
            Some(())
        }
        async fn raise(&mut self, _: WindowId) -> bool {
            false
        }
        async fn play(&mut self, (): &mut (), input: Input, (): (), _: bool) -> bool {
            self.played.push(input);
            true
        }
        async fn let_go(&mut self, (): &mut ()) {}
        async fn listen(&mut self, _: bool, _: Option<WindowId>) {}
        async fn holds(&mut self, _: WindowId) -> bool {
            true
        }
        async fn copies(&mut self, reading: Option<u64>) {
            self.reading = reading;
        }
        async fn put(&mut self, _: String) -> bool {
            true
        }
        fn notice(&mut self, _: Option<Notice>) {}
    }

    fn window(id: u32) -> Window {
        Window {
            id,
            native: id.into(),
            pid: 7,
            x: 0.0,
            y: 0.0,
            app: "Editor".into(),
            title: "Letter".into(),
            width: WIDE,
            height: WIDE,
            scale: 1.0,
        }
    }

    async fn session() -> (Session<Fake>, mpsc::Receiver<Bytes>) {
        let (say, said) = mpsc::channel(64);
        let desktop = Fake {
            sources: Sources {
                displays: Vec::new(),
                windows: vec![window(1), window(2)],
            },
            ..Fake::default()
        };
        let mut session = Session::new(desktop, say, mpsc::unbounded_channel().0);
        session.look().await;
        (session, said)
    }

    async fn show(session: &mut Session<Fake>) {
        let capture = ToHelper::Capture(link::Capture {
            generation: 1,
            source: Source::Window { id: 1 },
            size: (WIDE, WIDE),
            region: None,
            width: 400,
            height: 400,
            settings: stream::Settings {
                format: stream::Format {
                    codec: stream::Codec::H264,
                    anchors: false,
                    detail: false,
                },
                bitrate: 1_000_000,
                pace: stream::Pace::Watching,
            },
        });
        assert!(session.hear(capture).await && session.capture.is_some());
    }

    #[tokio::test]
    async fn only_the_named_writer_types_into_a_held_window_until_anyone_takes_it_back() {
        let (mut session, _said) = session().await;
        let fence = |serial, id| ToHelper::Fence {
            serial,
            target: Some(window(id).identity()),
            writing: true,
        };
        let input = || Input::Text { text: "a".into() };
        let types = |serial| ToHelper::WindowInput {
            serial,
            input: input(),
        };
        assert!(session.hear(fence(1, 1)).await);
        show(&mut session).await;
        session.hear(ToHelper::Input { input: input() }).await;
        session.hear(types(0)).await;
        assert!(session.desktop.played.is_empty());
        session.hear(types(1)).await;
        assert_eq!(session.desktop.played.len(), 1);
        session.happened(Event::Interrupted).await;
        session.hear(types(1)).await;
        assert_eq!(session.desktop.played.len(), 1, "after the person");
        assert!(session.hear(fence(2, 1)).await);
        session.desktop.away = Some(Away::Locked);
        session.look().await;
        assert!(session.capture.is_none());
        session.desktop.away = None;
        session.look().await;
        show(&mut session).await;
        session.hear(types(2)).await;
        assert_eq!(session.desktop.played.len(), 1, "after a lock");
        assert!(!session.hear(fence(3, 2)).await, "a second window");
    }

    #[tokio::test]
    async fn a_copy_leaves_only_from_the_present_capture_and_after_the_last_paste() {
        let (mut session, mut said) = session().await;
        show(&mut session).await;
        let copied = |reading: Option<u64>| Event::Copied {
            reading: reading.unwrap(),
            text: "secret".into(),
        };
        let before = session.desktop.reading;
        session
            .hear(ToHelper::Paste {
                text: "mine".into(),
            })
            .await;
        assert!(matches!(
            session.desktop.played.as_slice(),
            [
                Input::Key {
                    action: KeyAction::Down,
                    ..
                },
                Input::Key {
                    action: KeyAction::Up,
                    ..
                }
            ]
        ));
        while said.try_recv().is_ok() {}
        session.happened(copied(before)).await;
        assert!(said.try_recv().is_err(), "read before the paste");
        let reading = session.desktop.reading;
        session.happened(copied(reading)).await;
        assert!(said.try_recv().is_ok());
        session.desktop.away = Some(Away::Locked);
        session.happened(copied(reading)).await;
        assert!(said.try_recv().is_err(), "after a lock");
        session.hear(ToHelper::Stop).await;
        assert_eq!(session.desktop.reading, None);
    }
}
