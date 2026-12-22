use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::Duration,
};

use serde_json::Value;
use shared_browser::{Driver, Place, State, Viewer, Window, WindowEnd};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
use uuid::Uuid;

use super::{
    BrowserAct, BrowserAction, BrowserDoing, BrowserHighlight, BrowserPoint, BrowserState,
    BrowserTab, CanvasAnswer, CanvasBrowser, PipeEnds,
    browser_agent::{
        AgentBrowser, BrowserCommand, History, QUICK_LIMIT, Run, blocked, box_arguments,
        refused_error,
    },
    cut,
    engine::BrowserHost,
    files::Stamp,
    pipe::{self, Viewed},
};
use crate::text::Text;

const COMMAND_LIMIT: Duration = Duration::from_mins(2);
const HIGHLIGHT_WATCHED_LIMIT: Duration = Duration::from_secs(30);
const HIGHLIGHT_MAX_LIMIT: Duration = Duration::from_secs(60);
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(150);
const POINTER_LEAD: Duration = Duration::from_millis(280);
const FRAME_OFFSET_JS: &str = "(()=>{let x=0,y=0,w=window;try{while(w&&w!==w.top){const f=w.frameElement;if(!f)return{x:0,y:0,crossOrigin:true};const r=f.getBoundingClientRect(),s=w.parent.getComputedStyle(f);x+=r.left+(parseFloat(s.borderLeftWidth)||0)+(parseFloat(s.paddingLeft)||0);y+=r.top+(parseFloat(s.borderTopWidth)||0)+(parseFloat(s.paddingTop)||0);w=w.parent}return{x,y,crossOrigin:false,page:w.location.href}}catch{return{x:0,y:0,crossOrigin:true}}})()";
const FIRST_SIZE: (u32, u32) = (1280, 720);
const MOST_KEPT_ADDRESS: usize = 4096;
const FIRST_PAGE: &str = "about:blank";
/// Renaming this orphans existing browser profiles and their sign-ins.
pub(super) const KEPT_PROFILE: &str = "person";

pub(super) fn own_profile(data_root: &Path, id: Uuid) -> PathBuf {
    data_root
        .join("browser")
        .join("profiles")
        .join(id.to_string())
}

struct Highlighted {
    folder: PathBuf,
    target: String,
    page: Option<String>,
    _expiry: AbortOnDropHandle<()>,
}

struct Display {
    canvas: CanvasBrowser,
    address: Option<String>,
    tracked: Option<Highlighted>,
}

impl Display {
    fn clear(&mut self) -> bool {
        self.tracked = None;
        self.canvas.highlight.take().is_some()
    }
}

pub(super) struct Session {
    pub(super) id: Uuid,
    pub(super) retiring: Option<CancellationToken>,
    pub(super) folder: watch::Receiver<PathBuf>,
    pub(super) shared: watch::Receiver<bool>,
}

// State coalesces. Actions are ordered and retire with the browser that sent them.
pub(super) enum Event {
    Changed,
    Downloaded(PathBuf),
    LastTabClosed,
    Restart,
    Focus {
        at: u64,
        applied: oneshot::Sender<()>,
    },
}

pub(super) struct Updates {
    state: watch::Receiver<Display>,
    events: mpsc::Receiver<Event>,
}

impl Updates {
    pub(super) fn snapshot(&self) -> CanvasBrowser {
        self.state.borrow().canvas.clone()
    }

    pub(super) fn highlights(&self, at: u64) -> bool {
        self.state
            .borrow()
            .canvas
            .highlight
            .as_ref()
            .is_some_and(|shown| shown.at == at)
    }

    pub(super) async fn next(&mut self) -> Event {
        tokio::select! {
            _ = self.state.changed() => Event::Changed,
            Some(event) = self.events.recv() => event,
        }
    }
}

#[derive(PartialEq, Eq)]
enum Open {
    Watch,
    Requested,
}

fn closed() -> Text {
    text!("The shared browser is closed.")
}

fn stopped() -> Text {
    text!("The browser stopped. Try again.")
}

pub(super) struct Browser {
    session: Session,
    agent: AgentBrowser,
    host: Arc<BrowserHost>,
    stamp: Stamp,
    state: watch::Sender<Display>,
    events: mpsc::Sender<Event>,
    commands: tokio::sync::Mutex<History>,
    window: tokio::sync::Mutex<Option<Window>>,
    closed: CancellationToken,
}

impl Browser {
    pub(super) fn start(
        session: Session,
        agent: AgentBrowser,
        host: Arc<BrowserHost>,
        stamp: Stamp,
    ) -> (Arc<Self>, Updates) {
        let (width, height) = FIRST_SIZE;
        let own_sign_ins = *session.shared.borrow();
        let (events, receiver) = mpsc::channel(super::PIPE_QUEUE);
        let (state, watch) = watch::channel(Display {
            address: None,
            tracked: None,
            canvas: CanvasBrowser {
                state: BrowserState::Asleep,
                changed: stamp.next(),
                tabs: Vec::new(),
                width,
                height,
                getting: None,
                doing: None,
                highlight: None,
                last: None,
                problem: None,
                own_sign_ins,
            },
        });
        let browser = Arc::new(Self {
            session,
            agent,
            host,
            state,
            events,
            stamp,
            commands: tokio::sync::Mutex::default(),
            window: tokio::sync::Mutex::new(None),
            closed: CancellationToken::new(),
        });
        (
            browser,
            Updates {
                state: watch,
                events: receiver,
            },
        )
    }

    fn change(&self, change: impl FnOnce(&mut CanvasBrowser)) {
        self.state
            .send_modify(|display| change(&mut display.canvas));
    }

    pub(super) fn reopen_at(&self, address: Option<String>) {
        self.state.send_modify(|display| display.address = address);
    }

    pub(super) fn page(&self) -> Option<String> {
        self.state.borrow().address.clone()
    }

    pub(super) async fn page_file(&self, path: PathBuf) -> Option<String> {
        let window = self.window.lock().await.clone()?;
        window.page_file(path).await
    }

    async fn window(self: &Arc<Self>, intent: Open) -> Result<Window, Text> {
        let mut open = self.window.lock().await;
        if self.closed.is_cancelled() {
            return Err(text!("The session of this canvas closed."));
        }
        let problem = self.state.borrow().canvas.problem.clone();
        if intent == Open::Watch
            && let Some(problem) = problem.as_ref()
        {
            return Err(problem.clone());
        }
        if let Some(window) = open.as_ref() {
            match window.end_reason() {
                None => {
                    if problem.is_some() {
                        self.show(&window.state().borrow());
                    }
                    return Ok(window.clone());
                }
                Some(WindowEnd::LastTab) => return Err(closed()),
                // The pipe can reconnect before follow() publishes the failure.
                Some(WindowEnd::Disconnected) if intent == Open::Watch => return Err(stopped()),
                Some(_) => {}
            }
        }
        self.change(|state| {
            state.state = BrowserState::Starting;
            state.problem = None;
        });
        let window = self
            .closed
            .run_until_cancelled(self.open_window())
            .await
            .ok_or_else(|| text!("The session of this canvas closed."))?
            .map_err(|problem| self.problem(problem))?;
        *open = Some(window.clone());
        tokio::spawn(follow(
            Arc::downgrade(self),
            window.clone(),
            self.closed.clone(),
        ));
        Ok(window)
    }

    async fn open_window(&self) -> Result<Window, Text> {
        // A replacement uses the same window, profile and agent-browser socket names.
        self.wait_for_previous().await;
        let browsers = self
            .host
            .browsers(|part| self.change(|state| state.getting = Some(part)))
            .await?;
        self.change(|state| state.getting = None);
        let shared = *self.session.shared.borrow();
        let window = self.session.id.to_string();
        let place = Place {
            profile: if shared {
                window.clone()
            } else {
                KEPT_PROFILE.to_owned()
            },
            window,
            address: self.page().unwrap_or_else(|| FIRST_PAGE.to_owned()),
            folder: self.session.folder.borrow().clone(),
            shared,
        };
        browsers
            .open(place)
            .await
            .map_err(|problem| Text::plain(problem.to_string()))
    }

    fn show(&self, window: &State) -> bool {
        let tabs: Vec<_> = window
            .tabs
            .iter()
            .take(super::MOST_TABS)
            .map(|tab| BrowserTab {
                id: cut(&tab.id, 64),
                title: cut(&tab.title, super::MOST_TITLE),
                url: cut(&tab.address, super::MOST_URL),
                active: tab.active,
            })
            .collect();
        let mut remeasure = false;
        self.state.send_if_modified(|display| {
            let address =
                kept_address(&window.tabs).filter(|url| Some(*url) != display.address.as_deref());
            let state = &display.canvas;
            let resized = (state.width, state.height) != (window.width, window.height);
            if !resized
                && state.tabs == tabs
                && address.is_none()
                && state.state == BrowserState::Awake
                && state.problem.is_none()
            {
                return false;
            }
            if let Some(address) = address {
                display.address = Some(address.to_owned());
            }
            let page = page_url(&tabs);
            if page_url(&state.tabs) != page
                && !display
                    .tracked
                    .as_ref()
                    .and_then(|item| item.page.as_deref())
                    .is_some_and(|measured| Some(measured) == page)
            {
                display.clear();
            }
            let state = &mut display.canvas;
            remeasure = resized && state.highlight.is_some();
            state.state = BrowserState::Awake;
            state.tabs = tabs;
            state.width = window.width;
            state.height = window.height;
            state.problem = None;
            true
        });
        remeasure
    }

    fn clear_highlight(&self) {
        self.state.send_if_modified(Display::clear);
    }

    fn clear_highlight_if(&self, at: u64) {
        self.state.send_if_modified(|display| {
            display
                .canvas
                .highlight
                .as_ref()
                .is_some_and(|shown| shown.at == at)
                && display.clear()
        });
    }

    /// Finds an element in the page of the window, also when a frame holds it.
    async fn measure(
        &self,
        folder: &Path,
        driver: &Driver,
        target: &str,
    ) -> Result<Measured<RawBox>, Text> {
        let boxed = self
            .agent_browser(folder, &box_arguments(target), driver, QUICK_LIMIT)
            .await?;
        if boxed.code != 0 {
            return Ok(Measured::Refused(boxed.output));
        }
        let frame = self.frame_offset(folder, driver).await;
        Ok(in_window(&boxed.output, frame, target))
    }

    async fn point(&self, folder: &Path, window: &Window, target: &str) -> Option<BrowserPoint> {
        let Ok(Measured::Box(area, _)) = self.measure(folder, window.driver(), target).await else {
            return None;
        };
        middle(area, size_of(window))
    }

    pub(super) async fn run(
        self: &Arc<Self>,
        folder: PathBuf,
        arguments: Vec<String>,
        session: &str,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        let command = BrowserCommand::parse(&arguments);
        if let Some(refused) = command.refused() {
            return Err(refused_error(refused));
        }
        let mut history = self.commands.lock().await;
        let window = self.window(Open::Requested).await?;
        tokio::select! {
            biased;
            () = self.closed.cancelled() => Err(text!("The session of this canvas closed.")),
            end = window.closed() => Err(match end {
                WindowEnd::LastTab => closed(),
                _ => stopped(),
            }),
            result = self.run_in(&window, &mut history, folder, command, session, agent) => result,
        }
    }

    async fn run_in(
        self: &Arc<Self>,
        window: &Window,
        history: &mut History,
        folder: PathBuf,
        command: BrowserCommand<'_>,
        session: &str,
        agent: Option<String>,
    ) -> Result<CanvasAnswer, Text> {
        let used = history.since_use(window.used_at());
        let asked = window.state().borrow().dialog.clone();
        if let Some(dialog) = asked.as_ref().filter(|_| command.needs_page()) {
            return Ok(blocked(dialog, command.name, used.is_some()));
        }
        history.begin();
        let acting = command.acting();
        window.driven(acting).await;
        let driver = window.driver();
        let agent = agent.unwrap_or_else(|| "The agent".to_owned());
        if command.name == "highlight" {
            let json = command.json();
            let run = self
                .run_highlight(folder, window, command, session, agent, json)
                .await?;
            return Ok(if json {
                CanvasAnswer::Text {
                    text: run.output,
                    code: run.code,
                }
            } else {
                history.format_answer(run, session, used)
            });
        }
        if acting {
            self.clear_highlight();
        }
        if let Some((kind, target)) = command.doing {
            let point = match target.filter(|_| window.is_watched()) {
                Some(target) => self.point(&folder, window, target).await,
                None => None,
            };
            let doer = agent.clone();
            self.change(|state| {
                state.doing = Some(BrowserDoing {
                    agent: doer,
                    kind,
                    point,
                });
            });
            if point.is_some() {
                tokio::time::sleep(POINTER_LEAD).await;
            }
        }
        let run = match asked.filter(|_| command.name == "dialog" && !driver.is_attached()) {
            Some(dialog) => Ok(command.answer(window, dialog).await),
            None => {
                self.agent_browser(&folder, command.arguments, driver, COMMAND_LIMIT)
                    .await
            }
        };
        let action = acting.then(|| BrowserAction {
            agent,
            words: command.words(),
        });
        self.finish(action);
        let run = run.map_err(|problem| self.problem(problem))?;
        Ok(history.format_answer(run, session, used))
    }

    async fn run_highlight(
        self: &Arc<Self>,
        folder: PathBuf,
        window: &Window,
        command: BrowserCommand<'_>,
        session: &str,
        agent: String,
        json: bool,
    ) -> Result<Run, Text> {
        let refused = |message: String| Run {
            code: 1,
            output: if json {
                serde_json::json!({"success": false, "error":message}).to_string()
            } else {
                message
            },
        };
        let Some(target) = command.operand else {
            return Ok(refused("Missing element to highlight.".into()));
        };
        let ((x, y, width, height), page) = match self
            .measure_highlight(&folder, window, target)
            .await
            .map_err(|problem| self.problem(problem))?
        {
            Measured::Box(area, page) => (area, page),
            Measured::Refused(message) => return Ok(refused(message)),
        };
        let at = self.stamp.next();
        let expiry = self.clear_highlight_later(at, window.watched());
        self.state.send_modify(|display| {
            display.tracked = Some(Highlighted {
                folder,
                target: target.to_owned(),
                page,
                _expiry: expiry,
            });
            let state = &mut display.canvas;
            state.highlight = Some(BrowserHighlight {
                agent: cut(&agent, 64),
                x,
                y,
                width,
                height,
                at,
            });
            state.doing = None;
            state.last = Some(BrowserAction {
                agent,
                words: command.words(),
            });
            state.changed = at;
        });
        // A subsequent show command must not overtake this focus change.
        let (applied, receive) = oneshot::channel();
        self.events
            .send(Event::Focus { at, applied })
            .await
            .map_err(|_| stopped())?;
        receive.await.map_err(|_| stopped())?;
        let output = if json {
            serde_json::json!({
                "success": true,
                "data": { "target": target, "x": x, "y": y, "width": width, "height": height }
            })
            .to_string()
        } else {
            format!("Highlighted {target} on the browser of {session}.")
        };
        Ok(Run { code: 0, output })
    }

    async fn measure_highlight(
        &self,
        folder: &Path,
        window: &Window,
        target: &str,
    ) -> Result<Measured<Area>, Text> {
        let driver = window.driver();
        let scrolled = self
            .agent_browser(
                folder,
                &["scrollintoview".into(), "--".into(), target.to_owned()],
                driver,
                QUICK_LIMIT,
            )
            .await?;
        if scrolled.code != 0 {
            return Ok(Measured::Refused(scrolled.output));
        }
        Ok(match self.measure(folder, driver, target).await? {
            Measured::Box(area, page) => match bounds(area, size_of(window)) {
                Some(visible) => Measured::Box(visible, page),
                None => Measured::Refused(no_area(target)),
            },
            Measured::Refused(message) => Measured::Refused(message),
        })
    }

    async fn frame_offset(&self, folder: &Path, driver: &Driver) -> FrameOffset {
        let Ok(run) = self
            .agent_browser(
                folder,
                &["eval".into(), "--json".into(), FRAME_OFFSET_JS.into()],
                driver,
                QUICK_LIMIT,
            )
            .await
        else {
            return FrameOffset::UNKNOWN;
        };
        if run.code != 0 {
            return FrameOffset::UNKNOWN;
        }
        parse_frame_offset(&run.output)
    }

    async fn remeasure_highlight(&self, window: &Window) {
        let _one = self.commands.lock().await;
        let (folder, target, at) = {
            let display = self.state.borrow();
            let (Some(active), Some(shown)) = (&display.tracked, &display.canvas.highlight) else {
                return;
            };
            (active.folder.clone(), active.target.clone(), shown.at)
        };
        if !window.is_open() {
            return;
        }
        match self.measure_highlight(&folder, window, &target).await {
            Ok(Measured::Box((x, y, width, height), _)) => {
                self.change(|state| {
                    if let Some(shown) = state.highlight.as_mut().filter(|shown| shown.at == at) {
                        shown.x = x;
                        shown.y = y;
                        shown.width = width;
                        shown.height = height;
                    }
                });
            }
            Ok(Measured::Refused(_)) | Err(_) => self.clear_highlight_if(at),
        }
    }

    fn clear_highlight_later(
        self: &Arc<Self>,
        at: u64,
        mut watched: watch::Receiver<bool>,
    ) -> AbortOnDropHandle<()> {
        let weak = Arc::downgrade(self);
        let closed = self.closed.clone();
        AbortOnDropHandle::new(tokio::spawn(async move {
            if highlight_wait(&closed, &mut watched).await
                && let Some(browser) = weak.upgrade()
            {
                browser.clear_highlight_if(at);
            }
        }))
    }

    fn finish(&self, action: Option<BrowserAction>) {
        self.change(|state| {
            state.doing = None;
            if let Some(action) = action {
                state.last = Some(action);
                state.changed = self.stamp.next();
            }
        });
    }

    pub(super) async fn act(
        self: &Arc<Self>,
        BrowserAct::Wake: BrowserAct,
    ) -> Result<CanvasAnswer, Text> {
        self.window(Open::Requested).await?;
        Ok(CanvasAnswer::Done)
    }

    pub(super) async fn watch(self: &Arc<Self>, viewer: Viewer) -> Result<PipeEnds, Text> {
        let window = self.window(Open::Watch).await?;
        let pipe = window
            .watch(viewer)
            .await
            .map_err(|problem| Text::plain(problem.to_string()))?;
        Ok(pipe::carry(pipe))
    }

    fn problem(&self, problem: Text) -> Text {
        let english = problem.to_string();
        let shown = if english.chars().count() > 300 {
            Text::plain(english.chars().take(300).collect::<String>())
        } else {
            problem.clone()
        };
        self.suspend(BrowserState::Asleep, Some(shown));
        problem
    }

    fn suspend(&self, state: BrowserState, problem: Option<Text>) {
        self.state.send_modify(|display| {
            display.clear();
            let canvas = &mut display.canvas;
            canvas.state = state;
            canvas.getting = None;
            canvas.doing = None;
            canvas.problem = problem;
        });
    }

    fn window_ended(&self, reason: WindowEnd) -> Option<Event> {
        match reason {
            WindowEnd::LastTab => Some(Event::LastTabClosed),
            WindowEnd::Restart => {
                self.suspend(BrowserState::Starting, None);
                Some(Event::Restart)
            }
            WindowEnd::Closed | WindowEnd::Disconnected => {
                self.suspend(
                    BrowserState::Asleep,
                    (reason == WindowEnd::Disconnected).then(stopped),
                );
                None
            }
        }
    }

    pub(super) async fn change_profile(&self) {
        let shared = *self.session.shared.borrow();
        self.change(|state| state.own_sign_ins = shared);
        self.sleep().await;
    }

    async fn sleep(&self) {
        let mut slot = self.window.lock().await;
        if let Some(window) = slot.take() {
            window.close().await;
            window.closed().await;
            let session_id = self.session.id.to_string();
            self.host.remove_window(KEPT_PROFILE, &session_id).await;
            self.host.remove_window(&session_id, &session_id).await;
        }
        self.suspend(BrowserState::Asleep, None);
    }

    async fn wait_for_previous(&self) {
        if let Some(retiring) = &self.session.retiring {
            retiring.cancelled().await;
        }
    }

    pub(super) fn retire(self: Arc<Self>, remove_profile: bool) -> CancellationToken {
        self.closed.cancel();
        let retired = CancellationToken::new();
        let done = retired.clone().drop_guard();
        tokio::spawn(async move {
            let _done = done;
            if remove_profile {
                self.remove().await;
            } else {
                self.end().await;
                self.agent.forget_pages().await;
            }
        });
        retired
    }

    pub(super) async fn end(&self) {
        self.closed.cancel();
        self.wait_for_previous().await;
        self.sleep().await;
    }

    pub(super) async fn remove(&self) {
        self.end().await;
        if let Err(problem) = self.host.remove_profile(&self.session.id.to_string()).await {
            tracing::warn!(%problem, "the profile of a closed session stays");
        }
        self.agent.forget_pages().await;
    }

    async fn agent_browser(
        &self,
        folder: &Path,
        arguments: &[String],
        driver: &Driver,
        limit: Duration,
    ) -> Result<Run, Text> {
        self.closed
            .run_until_cancelled(self.agent.run(folder, arguments, driver, limit))
            .await
            .ok_or_else(|| text!("The session of this canvas closed."))?
    }
}

type RawBox = (f64, f64, f64, f64);
type Area = (u32, u32, u32, u32);

enum Measured<T> {
    Box(T, Option<String>),
    Refused(String),
}

fn no_area(target: &str) -> String {
    format!("Could not find a visible area for {target}.")
}

fn size_of(window: &Window) -> (u32, u32) {
    let state = window.state();
    let current = state.borrow();
    (current.width, current.height)
}

fn in_window(boxed: &str, frame: FrameOffset, target: &str) -> Measured<RawBox> {
    match (raw_box(boxed), frame) {
        (_, FrameOffset::CrossOrigin) => Measured::Refused(format!(
            "Cannot measure {target} inside a cross-origin iframe. Run `kodosi browser frame main` and highlight the iframe element instead."
        )),
        (None, _) => Measured::Refused(no_area(target)),
        (Some((left, top, width, height)), FrameOffset::Offset { dx, dy, page }) => {
            Measured::Box((left + dx, top + dy, width, height), page)
        }
    }
}

async fn highlight_wait(closed: &CancellationToken, watched: &mut watch::Receiver<bool>) -> bool {
    let max = tokio::time::sleep(HIGHLIGHT_MAX_LIMIT);
    tokio::pin!(max);
    let seen = tokio::select! {
        () = closed.cancelled() => return false,
        () = &mut max => false,
        res = watched.wait_for(|seen| *seen) => match res {
            Ok(_) => true,
            Err(_) => return false,
        },
    };
    if seen {
        tokio::select! {
            () = closed.cancelled() => return false,
            () = &mut max => {}
            () = tokio::time::sleep(HIGHLIGHT_WATCHED_LIMIT) => {}
        }
    }
    true
}

async fn follow(browser: Weak<Browser>, window: Window, closed: CancellationToken) {
    enum Update {
        State,
        Used,
        End(WindowEnd),
    }
    let mut state = window.state();
    state.mark_changed();
    let mut used = window.used();
    used.borrow_and_update();
    let mut remeasure = None;
    let mut downloads = HashSet::new();
    let ended = window.closed();
    tokio::pin!(ended);
    loop {
        let update = tokio::select! {
            biased;
            () = closed.cancelled() => return,
            reason = &mut ended => Update::End(reason),
            Ok(()) = state.changed() => Update::State,
            Ok(()) = used.changed() => Update::Used,
        };
        let Some(current) = browser.upgrade() else {
            return;
        };
        // A profile change or an explicit retry can already have replaced this window.
        let slot = current.window.lock().await;
        if !slot
            .as_ref()
            .is_some_and(|active| active.same_window(&window))
        {
            return;
        }
        if matches!(update, Update::Used) {
            drop(remeasure.take());
            current.clear_highlight();
            continue;
        }
        // The last tab can close in the same turn that a download finishes.
        let ready = {
            let snapshot = state.borrow_and_update();
            if matches!(update, Update::State) && current.show(&snapshot) {
                let weak = Arc::downgrade(&current);
                let resized = window.clone();
                remeasure = Some(AbortOnDropHandle::new(tokio::spawn(async move {
                    tokio::time::sleep(RESIZE_DEBOUNCE).await;
                    if let Some(browser) = weak.upgrade() {
                        browser.remeasure_highlight(&resized).await;
                    }
                })));
            }
            downloads.retain(|id| snapshot.downloads.iter().any(|entry| &entry.id == id));
            snapshot
                .downloads
                .iter()
                .filter(|entry| entry.done && downloads.insert(entry.id.clone()))
                .map(|entry| PathBuf::from(&entry.path))
                .collect::<Vec<_>>()
        };
        let end = match update {
            Update::End(reason) => current.window_ended(reason),
            _ => None,
        };
        drop(slot);
        for event in ready.into_iter().map(Event::Downloaded).chain(end) {
            if current.events.send(event).await.is_err() {
                return;
            }
        }
        if matches!(update, Update::End(_)) {
            return;
        }
    }
}

fn kept_address(tabs: &[shared_browser::Tab]) -> Option<&str> {
    tabs.iter()
        .find(|tab| tab.active)
        .map(|tab| tab.address.as_str())
        .filter(|address| address.starts_with("http") && address.len() <= MOST_KEPT_ADDRESS)
}

fn page_url(list: &[BrowserTab]) -> Option<&str> {
    list.iter().find(|tab| tab.active).map(|tab| page(&tab.url))
}

fn page(address: &str) -> &str {
    let address = &address[..address.floor_char_boundary(super::MOST_URL)];
    address.split('#').next().unwrap_or(address)
}

fn middle(
    (left, top, box_width, box_height): RawBox,
    (width, height): (u32, u32),
) -> Option<BrowserPoint> {
    let x = left + box_width / 2.0;
    let y = top + box_height / 2.0;
    (x >= 0.0 && y >= 0.0 && x < f64::from(width) && y < f64::from(height)).then_some(
        BrowserPoint {
            x: x as u32,
            y: y as u32,
        },
    )
}

#[derive(Debug, PartialEq)]
enum FrameOffset {
    Offset {
        dx: f64,
        dy: f64,
        page: Option<String>,
    },
    CrossOrigin,
}

impl FrameOffset {
    const UNKNOWN: Self = Self::Offset {
        dx: 0.0,
        dy: 0.0,
        page: None,
    };
}

fn parse_frame_offset(output: &str) -> FrameOffset {
    let Ok(found) = serde_json::from_str::<Value>(output.trim()) else {
        return FrameOffset::UNKNOWN;
    };
    let result = if found["data"]["result"].is_object() {
        &found["data"]["result"]
    } else {
        &found["data"]
    };
    if result["crossOrigin"].as_bool() == Some(true) {
        return FrameOffset::CrossOrigin;
    }
    let dx = result["x"]
        .as_f64()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let dy = result["y"]
        .as_f64()
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    let page = result["page"].as_str().map(|href| page(href).to_owned());
    FrameOffset::Offset { dx, dy, page }
}

fn raw_box(output: &str) -> Option<RawBox> {
    let found = serde_json::from_str::<Value>(output.trim()).ok()?;
    let side = |name: &str| {
        found["data"][name]
            .as_f64()
            .filter(|value| value.is_finite())
    };
    Some((side("x")?, side("y")?, side("width")?, side("height")?))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounds are clamped inside the positive viewport limits"
)]
fn bounds((x, y, box_width, box_height): RawBox, (width, height): (u32, u32)) -> Option<Area> {
    if box_width <= 0.0 || box_height <= 0.0 || width == 0 || height == 0 {
        return None;
    }
    let max_x = f64::from(width.min(super::MOST_SIDE));
    let max_y = f64::from(height.min(super::MOST_SIDE));
    let left = x.clamp(0.0, max_x);
    let top = y.clamp(0.0, max_y);
    let right = (x + box_width).clamp(0.0, max_x);
    let bottom = (y + box_height).clamp(0.0, max_y);
    if right - left < 1.0 || bottom - top < 1.0 {
        return None;
    }
    let left_px = left.floor().min(max_x - 1.0) as u32;
    let top_px = top.floor().min(max_y - 1.0) as u32;
    let right_px = right.ceil().min(max_x) as u32;
    let bottom_px = bottom.ceil().min(max_y) as u32;
    let clamped_width = right_px.saturating_sub(left_px);
    let clamped_height = bottom_px.saturating_sub(top_px);
    (clamped_width > 0 && clamped_height > 0).then_some((
        left_px,
        top_px,
        clamped_width,
        clamped_height,
    ))
}

pub(super) fn left_profiles(data_root: &Path, returning: &HashSet<Uuid>) -> Vec<PathBuf> {
    let profiles = data_root.join("browser").join("profiles");
    let roots = std::iter::once(profiles.clone()).chain(shared_browser::profile_cache(&profiles));
    roots
        .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry
                    .file_name()
                    .to_str()
                    .and_then(|name| Uuid::parse_str(name).ok())
                    .is_some_and(|id| !returning.contains(&id))
        })
        .map(|entry| entry.path())
        .collect()
}

impl Viewed for shared_browser::Pipe {
    const OUTGOING: usize = 4;

    async fn send(&self, message: Vec<u8>) -> bool {
        Self::send(self, &message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        Self::receive(self).await.map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_lands_on_an_element_inside_a_frame() {
        let frame =
            parse_frame_offset(r#"{"data":{"result":{"x":100,"y":50,"crossOrigin":false}}}"#);
        let boxed = r#"{"data":{"x":10,"y":20,"width":40,"height":10}}"#;
        let Measured::Box(area, _) = in_window(boxed, frame, "@e1") else {
            panic!("the element has an area");
        };
        assert_eq!(
            middle(area, (800, 600)),
            Some(BrowserPoint { x: 130, y: 75 })
        );
    }
}
