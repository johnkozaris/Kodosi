use std::time::Duration;

use bytes::Bytes;
use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CGPoint, CGRect};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use screen::link::{self, Access, Away, FromHelper, Source, Sources, ToHelper, WindowId};
use stream::viewer::Input;
use stream_encode::Settings;
use tokio::sync::mpsc;

use super::{
    app,
    capture::{Capture, Wanted},
    clipboard::{self, Clipboard},
    hand,
    power::{self, Power},
    raise,
    sources::{self, Content},
};
use crate::common::{self, Frames};

const RAISING: Duration = Duration::from_millis(50);
const COPIES_EVERY: Duration = Duration::from_millis(500);

pub(super) enum Event {
    Stopped,
    Physical(Physical),
    Failed(u64, String),
    Copied {
        generation: u64,
        seen: isize,
        text: String,
    },
    Changed,
    Listed(Option<Content>),
}

pub(super) enum Physical {
    Key,
    Pointer(CGPoint),
    Stop,
}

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

pub(super) fn serve(
    token: String,
    say: mpsc::Sender<Bytes>,
    saying: mpsc::Receiver<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    hearing: mpsc::UnboundedReceiver<Event>,
) {
    common::run(async move {
        tokio::spawn(common::write(saying));
        Session::new(say, events).run(token, hearing).await;
    });
}

#[derive(Default, PartialEq, Eq)]
enum Listing {
    #[default]
    Idle,
    Waiting,
    Retired,
}

impl Listing {
    fn start(&mut self) -> bool {
        if *self != Self::Idle {
            return false;
        }
        *self = Self::Waiting;
        true
    }

    fn retire(&mut self) {
        if *self == Self::Waiting {
            *self = Self::Retired;
        }
    }

    fn finish(&mut self) -> bool {
        std::mem::take(self) == Self::Waiting
    }
}

struct Session {
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
    access: Access,
    away: Option<Away>,
    slept: bool,
    watched: bool,
    power: Power,
    listing: Listing,
    content: Option<Content>,
    sources: Sources,
    capture: Option<Capture>,
    clipboard: Clipboard,
    bound: Option<WindowId>,
    writer: Option<u64>,
    requested: bool,
}

impl Session {
    fn new(say: mpsc::Sender<Bytes>, events: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            say,
            events,
            access: Access::default(),
            away: None,
            slept: false,
            watched: false,
            power: Power::default(),
            listing: Listing::Idle,
            content: None,
            sources: Sources::default(),
            capture: None,
            clipboard: Clipboard::default(),
            bound: None,
            writer: None,
            requested: false,
        }
    }

    async fn run(&mut self, token: String, mut events: mpsc::UnboundedReceiver<Event>) {
        self.access = access();
        self.away = self.away_now();
        self.tell(common::hello(token, self.access, self.away))
            .await;
        let mut hearing = common::commands();
        let mut looking = common::look_interval();
        let mut copies = tokio::time::interval(COPIES_EVERY);
        copies.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut physical = tokio::time::interval(Duration::from_millis(50));
        physical.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                said = hearing.recv() => {
                    let Some(said) = said else {
                        break;
                    };
                    if !self.hear(said).await {
                        break;
                    }
                }
                Some(event) = events.recv() => self.event(event).await,
                _ = looking.tick() => {
                    if self.bound.is_some() && !app::listening().await { break; }
                    self.look().await;
                }
                _ = copies.tick(), if self.bound.is_none() && self.active().is_some() => self.copies(),
                _ = physical.tick(), if self.bound.is_some() => {
                    if self.bound_window().is_none() {
                        break;
                    }
                }
            }
        }
        self.stop().await;
    }

    async fn hear(&mut self, said: ToHelper) -> bool {
        match said {
            ToHelper::Capture { source, .. }
                if self.bound.is_some_and(|target| {
                    source != (Source::Window { id: target.id }) || self.bound_window().is_none()
                }) =>
            {
                return false;
            }
            ToHelper::Capture { .. } if !self.available() => self.look().await,
            ToHelper::Capture {
                generation,
                source,
                region,
                width,
                height,
                settings,
                ..
            } => {
                let wanted = Wanted {
                    source,
                    region,
                    width,
                    height,
                    detail: settings.format.detail,
                };
                if let Err(problem) = self.capture(generation, wanted, settings).await {
                    self.fail(generation, problem).await;
                }
            }
            ToHelper::Stop => self.stop().await,
            ToHelper::Encoder { command } => {
                if let Some(frames) = self.active().map(|capture| &capture.frames) {
                    frames.lock().encoder.command(&command);
                }
            }
            ToHelper::Input { input } => {
                if self.bound.is_none() {
                    self.play(&input).await;
                }
            }
            ToHelper::Fence {
                serial,
                target,
                writing,
            } => {
                self.let_go();
                self.writer = None;
                let compatible = target.is_none() || self.bound.is_none() || self.bound == target;
                self.bound = target;
                let accepted = compatible
                    && (target.is_none()
                        || (self.bound_window().is_some()
                            && self.access.input
                            && self.available()));
                hand::watch(target.map(|window| window.pid));
                self.follow();
                let accepted = accepted && (target.is_none() || app::listening().await);
                if accepted
                    && writing
                    && !hand::busy()
                    && let Some(target) = target
                    && sources::front_window().is_none_or(|front| front.id != target.id)
                    && raise::activate(target).await
                {
                    tokio::time::sleep(RAISING).await;
                }
                let accepted = accepted && (target.is_none() || self.available());
                self.writer = (accepted && writing && target.is_some()).then_some(serial);
                self.tell(FromHelper::Fenced { serial, accepted }).await;
                if !accepted {
                    return false;
                }
            }
            ToHelper::WindowInput { serial, input } => {
                if self.writer == Some(serial) {
                    self.play(&input).await;
                }
            }
            ToHelper::Notice { notice } => {
                let first = notice.is_some() && !self.watched;
                self.watched = notice.is_some();
                app::notice(notice);
                if first {
                    self.slept = false;
                    self.look().await;
                }
            }
            ToHelper::Paste { text } => {
                let [down, up] = common::paste_keys();
                if self.bound.is_none()
                    && self.watched
                    && let Some(bounds) = self.destination(&down).await
                    && self.available()
                    && !hand::busy()
                    && let Some(capture) = &mut self.capture
                    && self.clipboard.put(&text)
                {
                    capture.hands.play(&down, bounds, false);
                    capture.hands.play(&up, bounds, false);
                }
            }
            ToHelper::Ask => {
                if !self.access.screen {
                    CGRequestScreenCaptureAccess();
                } else if !self.access.input {
                    ask_control();
                }
            }
            ToHelper::Look => {
                self.requested = true;
                self.look().await;
                if !self.access.screen || self.away.is_some() {
                    self.reply_access().await;
                }
            }
            ToHelper::Quit => return false,
        }
        true
    }

    async fn capture(
        &mut self,
        generation: u64,
        wanted: Wanted,
        settings: Settings,
    ) -> Result<(), String> {
        if let Some(earlier) = self.capture.take_if(|current| {
            current.frames.generation != generation || current.source != wanted.source
        }) {
            self.end_input();
            earlier.stop().await;
        }
        let content = self
            .content
            .as_ref()
            .ok_or("Kodosi Screen has not listed the screens yet")?;
        if let Some(capture) = &self.capture {
            capture.frames.lock().encoder.configure(settings);
            return capture.update(content, wanted).await;
        }
        self.clipboard.settle();
        let frames = Frames::new(
            generation,
            settings,
            self.say.clone(),
            self.events.clone(),
            Event::Failed,
            permitted,
        );
        let window = match wanted.source {
            Source::Display { .. } => None,
            Source::Window { id } => Some(
                self.sources
                    .window(id)
                    .ok_or("the window is gone")?
                    .identity(),
            ),
        };
        self.capture = Some(Capture::start(content, wanted, window, frames).await?);
        if !self.available() {
            self.stop().await;
            self.look().await;
            return Ok(());
        }
        self.power.keep_awake(true);
        self.follow();
        Ok(())
    }

    fn follow(&self) {
        let capture = self
            .active()
            .map(|capture| (capture.source, capture.frames.generation));
        app::follow(
            capture,
            self.access.input && (capture.is_some() || self.bound.is_some()),
        );
    }

    fn end_input(&mut self) {
        app::follow(
            None,
            self.bound.is_some() && self.access.input && self.available(),
        );
    }

    fn let_go(&mut self) {
        if let Some(capture) = &mut self.capture {
            capture.hands.let_go();
        }
    }

    async fn stop(&mut self) {
        self.end_input();
        if let Some(capture) = self.capture.take() {
            capture.stop().await;
        }
        self.power.keep_awake(false);
    }

    async fn fail(&mut self, generation: u64, problem: String) {
        self.stop().await;
        self.tell(FromHelper::Failed {
            generation: Some(generation),
            problem,
        })
        .await;
        self.look().await;
    }

    async fn event(&mut self, event: Event) {
        match event {
            Event::Physical(Physical::Stop) if self.bound.is_none() => {}
            Event::Stopped | Event::Physical(Physical::Stop) => {
                self.writer = None;
                self.let_go();
                app::notice(None);
                self.tell(FromHelper::Stopped).await;
                self.stop().await;
            }
            Event::Physical(action) => {
                let Some(window) = self.bound else { return };
                let touched = match action {
                    Physical::Key => {
                        sources::front_window().is_some_and(|front| front.id == window.id)
                    }
                    // A menu of the app lies over its window, and an overlay that lets
                    // clicks through can too. The person at the computer comes first.
                    Physical::Pointer(at) => {
                        sources::front_window_at(at) == Some(window.id)
                            || app::window_under(at).await == Some(window.id)
                    }
                    Physical::Stop => unreachable!(),
                };
                if touched {
                    self.interrupt(FromHelper::Interrupted).await;
                }
            }
            Event::Failed(generation, problem) => {
                if self
                    .active()
                    .is_some_and(|capture| capture.frames.generation == generation)
                {
                    self.fail(generation, problem).await;
                }
            }
            Event::Changed => {
                self.listing.retire();
                self.look().await;
            }
            Event::Listed(content) => {
                self.listed(content).await;
                if self.listing == Listing::Idle {
                    self.reply_access().await;
                }
            }
            Event::Copied {
                generation,
                seen,
                text,
            } => {
                if self.bound.is_none()
                    && self
                        .active()
                        .is_some_and(|capture| capture.frames.generation == generation)
                    && seen == self.clipboard.seen()
                {
                    self.tell(FromHelper::Copied { generation, text }).await;
                }
            }
        }
    }

    fn available(&self) -> bool {
        self.away.is_none() && self.access.screen && permitted()
    }

    fn active(&self) -> Option<&Capture> {
        self.capture.as_ref().filter(|_| self.available())
    }

    fn copies(&mut self) {
        let Some(generation) = self.active().map(|capture| capture.frames.generation) else {
            return;
        };
        if !self.clipboard.changed() {
            return;
        }
        let seen = self.clipboard.seen();
        let events = self.events.clone();
        tokio::spawn(async move {
            if let Ok(Some(text)) = tokio::task::spawn_blocking(clipboard::copied).await {
                drop(events.send(Event::Copied {
                    generation,
                    seen,
                    text,
                }));
            }
        });
    }

    fn bound_window(&self) -> Option<sources::Placed> {
        sources::current(self.bound?)
    }

    async fn interrupt(&mut self, reason: FromHelper) {
        self.writer = None;
        self.let_go();
        self.tell(reason).await;
    }

    async fn destination(&mut self, input: &Input) -> Option<CGRect> {
        let capture = self.active()?;
        let window = capture.hands.window;
        if !self.access.input
            || self.bound.is_some() && self.bound != window
            || hand::busy() && !input.releases()
        {
            return None;
        }
        let Some(window) = window else {
            return sources::bounds(capture.source);
        };
        let target = sources::current(window)?;
        if self.bound.is_some() {
            return alone(target, input).await.then_some(target.bounds);
        }
        // The app that got the press gets the rest of it, also outside the window.
        if input.releases() || capture.hands.drags(input) {
            return Some(target.bounds);
        }
        let over = over(target, input).await?;
        let own = over.owner == target.owner
            && (over.floats() || capture.hands.attached == Some(over.id));
        if over.id == target.id || own {
            return Some(target.bounds);
        }
        if !input.takes_control() || !raise::activate(window).await {
            return None;
        }
        tokio::time::sleep(RAISING).await;
        let target = sources::current(window)?;
        let over = self::over(target, input).await?;
        if over.owner != target.owner {
            return None;
        }
        // A sheet, a popover or a list is a window of its own, and stays over the window that it belongs to.
        self.capture.as_mut()?.hands.attached = Some(over.id);
        Some(target.bounds)
    }

    async fn play(&mut self, input: &Input) {
        if let Some(bounds) = self.destination(input).await
            && self.available()
            && (!hand::busy() || input.releases())
            && let Some(capture) = &mut self.capture
        {
            capture.hands.play(input, bounds, self.bound.is_some());
        } else if self.bound.is_some() && !input.hover() {
            self.interrupt(FromHelper::Obstructed).await;
        }
    }

    async fn look(&mut self) {
        self.check_access().await;
        let away = self.away_now();
        if away.is_some() || !self.access.screen {
            self.listing.retire();
            self.set_away(away).await;
        } else if self.listing.start() {
            let events = self.events.clone();
            Content::request(move |content| {
                drop(events.send(Event::Listed(content)));
            });
        }
    }

    async fn listed(&mut self, content: Option<Content>) {
        if !self.listing.finish() {
            self.look().await;
            return;
        }
        let Some(content) = content else {
            return;
        };
        if let Some(away) = power::session_away() {
            self.slept = false;
            self.set_away(Some(away)).await;
            return;
        }
        if !CGPreflightScreenCaptureAccess() {
            self.check_access().await;
            return;
        }
        if let Some(capture) = self.active() {
            capture.refresh_origin(&content);
        }
        let sources = content.sources();
        self.content = Some(content);
        if self.requested || !same(&sources, &self.sources) {
            self.sources = sources.clone();
            self.tell(FromHelper::Sources { sources }).await;
        }
        self.set_away(None).await;
    }

    async fn set_away(&mut self, away: Option<Away>) {
        if away != self.away {
            self.away = away;
            if away.is_some() {
                self.writer = None;
                self.content = None;
                self.stop().await;
            }
            self.tell(FromHelper::Away { away }).await;
        }
    }

    fn away_now(&mut self) -> Option<Away> {
        if let Some(away) = power::session_away() {
            self.slept = false;
            return Some(away);
        }
        let asleep = power::display_asleep();
        let slept = std::mem::replace(&mut self.slept, asleep);
        if asleep && self.watched {
            self.power.wake();
        }
        (asleep && slept).then_some(Away::Asleep)
    }

    async fn reply_access(&mut self) {
        if std::mem::take(&mut self.requested) {
            self.tell(FromHelper::Access {
                access: self.access,
            })
            .await;
        }
    }

    async fn check_access(&mut self) {
        let access = access();
        let old = std::mem::replace(&mut self.access, access);
        if old != access {
            if !access.input || !access.screen {
                self.writer = None;
            }
            if !access.screen {
                self.listing.retire();
                self.content = None;
                self.stop().await;
            } else {
                if !access.input {
                    self.let_go();
                }
                self.follow();
            }
        }
        if old != access && !self.requested {
            self.tell(FromHelper::Access { access }).await;
        }
        if old.screen && !access.screen {
            self.sources = Sources::default();
            self.tell(FromHelper::Sources {
                sources: Sources::default(),
            })
            .await;
        }
    }

    async fn tell(&self, message: FromHelper) {
        drop(self.say.send(link::json(&message)).await);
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
async fn alone(target: sources::Placed, input: &Input) -> bool {
    let Input::Mouse { x, y, .. } = input else {
        return raise::focused(target).await;
    };
    let at = point(&target, *x, *y);
    sources::contains(target.bounds, at) && app::window_under(at).await == Some(target.id)
}

fn same(sources: &Sources, known: &Sources) -> bool {
    fn by_id(sources: &Sources) -> Vec<&screen::link::Window> {
        let mut windows: Vec<_> = sources.windows.iter().collect();
        windows.sort_unstable_by_key(|window| window.id);
        windows
    }
    sources.displays == known.displays
        && (sources.windows == known.windows
            || (sources.windows.len() == known.windows.len() && by_id(sources) == by_id(known)))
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

fn permitted() -> bool {
    power::session_away().is_none() && CGPreflightScreenCaptureAccess()
}

fn access() -> Access {
    Access {
        screen: CGPreflightScreenCaptureAccess(),
        // SAFETY: `AXIsProcessTrusted` takes no arguments and queries this process's Accessibility grant.
        input: unsafe { AXIsProcessTrusted() },
    }
}

#[cfg(test)]
mod tests {
    use super::{Listing, Session, same};
    use screen::link::{Away, Sources, Window};
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn returning_to_the_console_does_not_restore_the_old_writer() {
        let (say, _said) = mpsc::channel(2);
        let (events, _hearing) = mpsc::unbounded_channel();
        let mut session = Session::new(say, events);
        session.writer = Some(7);
        session.set_away(Some(Away::Locked)).await;
        session.set_away(None).await;
        assert!(session.writer.is_none());
    }

    #[test]
    fn a_slow_listing_is_coalesced_and_cannot_cross_a_lock() {
        let mut listing = Listing::default();
        assert!(listing.start());
        assert!(!listing.start());
        listing.retire();
        listing.retire();
        assert!(!listing.start());
        assert!(!listing.finish());
        assert!(listing.start());
        assert!(listing.finish());
        assert!(!listing.finish());
    }

    #[test]
    fn order_changes_are_free_but_a_renamed_window_is_published() {
        let known = Sources {
            displays: Vec::new(),
            windows: [1, 2]
                .map(|id| Window {
                    id,
                    native: u64::from(id),
                    pid: 12,
                    x: 0.0,
                    y: 0.0,
                    app: "Editor".into(),
                    title: format!("Document {id}"),
                    width: 400.0,
                    height: 300.0,
                    scale: 2.0,
                })
                .into(),
        };
        let mut current = known.clone();
        current.windows.reverse();
        assert!(same(&current, &known));
        current.windows[0].title.push('!');
        assert!(!same(&current, &known));
        current.windows.clear();
        assert!(!same(&current, &known));
    }
}
