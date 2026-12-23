mod commands;
mod focus;
mod shared;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    os::raw::c_int,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use cef::*;
use shared_browser::{
    Dialog, MenuItem,
    link::{EngineTab, FromEngine, MOST_ICON, ToEngine},
};
use stream_encode::Encoder;

use crate::{filters, link::Link, renderer};

pub(crate) use commands::{
    OPAQUE_WHITE, after_created, before_close, create_tab, page_process_ended, window_info,
};
use focus::{Focus, TabChange};
pub(crate) use shared::{Painting, Shared};
#[cfg(target_os = "macos")]
pub(crate) use shared::{drawn_at, look_at_stills, redraw};

const REPORT_INTERVAL: Duration = Duration::from_millis(50);
const RELOAD_WAIT: Duration = Duration::from_mins(1);
const SEEN_FRAME_RATE: c_int = 60;
const BACKGROUND_FRAME_RATE: c_int = 20;

static BLOCKED_REPORT: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

pub(crate) fn start(link: Link) {
    link.send(&FromEngine::Encodes {
        codecs: Encoder::encodable(),
    });
    ENGINE.set(Some(Engine::new(link)));
}

pub(crate) fn post(command: ToEngine) {
    later(0, move || commands::run(command));
}

type Work = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct WorkTaskBuilder {
        work: Arc<Mutex<Option<Work>>>,
    }

    impl Task {
        fn execute(&self) {
            let work = self.work.lock().ok().and_then(|mut work| work.take());
            if let Some(work) = work {
                work();
            }
        }
    }
}

/// Runs `work` on the browser's own thread after so many milliseconds. Says no when that thread
/// takes no more work.
fn later(delay: i64, work: impl FnOnce() + Send + 'static) -> bool {
    let mut task = WorkTaskBuilder::new(Arc::new(Mutex::new(Some(Box::new(work)))));
    let posted = if delay == 0 {
        post_task(ThreadId::UI, Some(&mut task))
    } else {
        post_delayed_task(ThreadId::UI, Some(&mut task), delay)
    };
    posted != 0
}

pub(crate) fn blocked_soon() {
    if !BLOCKED_REPORT.swap(true, Ordering::AcqRel) {
        later(0, || {
            BLOCKED_REPORT.store(false, Ordering::Release);
            with(|engine| engine.report_soon());
        });
    }
}

/// Has the page that `browser` names draw itself again.
fn repaint(browser: impl FnOnce(&mut Engine) -> Option<Browser>) {
    if let Some(host) = with(browser).flatten().and_then(|browser| browser.host()) {
        host.invalidate(PaintElementType::VIEW);
    }
}

/// A CEF call inside `work` can run a handler that calls `with` again, which then returns `None`.
pub(crate) fn with<R>(work: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|engine| {
        let mut engine = engine.try_borrow_mut().ok()?;
        engine.as_mut().map(work)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Tab {
        window: i64,
        opener: Option<i64>,
        ask: Option<i64>,
        focus: Option<u64>,
    },
    Page {
        page: i64,
    },
}

struct PendingDialog {
    dialog: Dialog,
    callback: JsdialogCallback,
}

struct Window {
    shared: Rc<Shared>,
    focus: Focus,
    closing: bool,
}

struct Tab {
    browser: Browser,
    window: i64,
    opener: Option<i64>,
    ask: Option<i64>,
    ended: Option<Instant>,
    target: Option<String>,
    title: String,
    address: String,
    loading: bool,
    shape: String,
    icon: String,
    dialog: Option<PendingDialog>,
    closing: bool,
    observer: Option<Registration>,
}

struct Page {
    browser: Option<Browser>,
    observer: Option<Registration>,
    shared: Rc<Shared>,
    closing: bool,
}

pub(crate) struct Engine {
    link: Link,
    windows: BTreeMap<i64, Window>,
    tabs: BTreeMap<i64, Tab>,
    pages: HashMap<i64, Page>,
    page_of_browser: HashMap<i64, i64>,
    /// The tab and the frame that each open list is in.
    frames: HashMap<i64, (i64, String)>,
    next_frame: i64,
    next_message: c_int,
    dialogs: u64,
    /// The host does not know the tabs as they are now.
    changed: bool,
    /// A report is on its way to this thread.
    reporting: bool,
    reported_at: Option<Instant>,
    quitting: bool,
    page_context: Option<RequestContext>,
}

impl Engine {
    fn new(link: Link) -> Self {
        Self {
            link,
            windows: BTreeMap::new(),
            tabs: BTreeMap::new(),
            pages: HashMap::new(),
            page_of_browser: HashMap::new(),
            frames: HashMap::new(),
            next_frame: 1,
            next_message: 1,
            dialogs: 0,
            changed: false,
            reporting: false,
            reported_at: None,
            quitting: false,
            page_context: None,
        }
    }

    pub(crate) fn link(&self) -> &Link {
        &self.link
    }

    fn shared_of(&self, window: i64) -> Option<Rc<Shared>> {
        self.windows
            .get(&window)
            .map(|window| window.shared.clone())
    }

    fn browsers_of(&self, window: i64) -> Vec<Browser> {
        self.tabs
            .values()
            .filter(|tab| tab.window == window)
            .map(|tab| tab.browser.clone())
            .collect()
    }

    fn browser_of(&self, tab: i64) -> Option<Browser> {
        self.tabs.get(&tab).map(|tab| tab.browser.clone())
    }

    pub(crate) fn prepare_sound(&self, tab: i64) -> bool {
        self.tabs
            .get(&tab)
            .and_then(|tab| self.windows.get(&tab.window))
            .is_some_and(|window| !window.closing)
    }

    /// Tells the host the tabs, once in an interval at most.
    fn report_soon(&mut self) {
        self.changed = true;
        if self.reporting {
            return;
        }
        let wait = self.reported_at.map_or(Duration::ZERO, |at| {
            REPORT_INTERVAL.saturating_sub(at.elapsed())
        });
        let delay = i64::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(i64::MAX);
        self.reporting = later(delay, || {
            with(|engine| {
                engine.reporting = false;
                if engine.changed {
                    engine.report();
                }
            });
        });
    }

    fn report(&mut self) {
        self.changed = false;
        self.reported_at = Some(Instant::now());
        let tabs = self
            .tabs
            .iter()
            .map(|(id, tab)| EngineTab {
                id: *id,
                window: tab.window,
                target: tab.target.clone(),
                title: tab.title.clone(),
                address: tab.address.clone(),
                selection: self
                    .windows
                    .get(&tab.window)
                    .filter(|window| window.focus.active == Some(*id) && !window.closing)
                    .map(|window| window.shared.sound.selection()),
                loading: tab.loading,
                blocked: filters::blocked(*id),
                ask: tab.ask,
                dialog: tab.dialog.as_ref().map(|pending| pending.dialog.clone()),
            })
            .collect();
        if !self.link.tabs(tabs) {
            self.report_soon();
        }
    }

    fn message_id(&mut self) -> c_int {
        let id = self.next_message;
        self.next_message = self.next_message.wrapping_add(1).max(1);
        id
    }

    pub(crate) fn place_popup(
        &mut self,
        opener: i64,
        disposition: WindowOpenDisposition,
    ) -> Option<(Origin, Rc<Shared>)> {
        let window = self.tabs.get(&opener)?.window;
        let known = self
            .windows
            .get_mut(&window)
            .filter(|known| !known.closing)?;
        let focus = (disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB)
            .then(|| known.focus.request());
        Some((
            Origin::Tab {
                window,
                opener: Some(opener),
                ask: None,
                focus,
            },
            known.shared.clone(),
        ))
    }

    fn created(&mut self, browser: &Browser, origin: Origin) -> Option<(c_int, TabChange)> {
        let mut change = TabChange::default();
        let id = i64::from(browser.identifier());
        let quitting = self.quitting;
        let kept = match origin {
            Origin::Tab {
                window,
                opener,
                ask,
                focus,
            } => {
                let kept = match self.windows.get_mut(&window) {
                    Some(known) if !known.closing && !quitting => {
                        change = known.focus.created(id, focus);
                        if change.show.is_some() {
                            known.shared.sound.retire();
                        }
                        true
                    }
                    _ => false,
                };
                self.tabs.insert(
                    id,
                    Tab {
                        browser: browser.clone(),
                        window,
                        opener,
                        ask,
                        ended: None,
                        target: None,
                        title: String::new(),
                        address: String::new(),
                        loading: true,
                        shape: String::new(),
                        icon: String::new(),
                        dialog: None,
                        closing: false,
                        observer: None,
                    },
                );
                self.report_soon();
                kept
            }
            Origin::Page { page } => {
                self.page_of_browser.insert(id, page);
                match self.pages.get_mut(&page) {
                    Some(known) if !known.closing && !quitting => {
                        known.browser = Some(browser.clone());
                        true
                    }
                    _ => false,
                }
            }
        };
        kept.then(|| (self.message_id(), change))
    }

    pub(crate) fn observing(&mut self, browser: i64, registration: Option<Registration>) {
        if let Some(tab) = self.tabs.get_mut(&browser) {
            tab.observer = registration;
        } else if let Some(page) = self
            .page_of_browser
            .get(&browser)
            .and_then(|page| self.pages.get_mut(page))
        {
            page.observer = registration;
        }
    }

    pub(crate) fn target_known(&mut self, browser: i64, target: String) {
        if let Some(tab) = self.tabs.get_mut(&browser) {
            tab.target = Some(target);
            tab.observer = None;
            self.report_soon();
        } else if let Some(page) = self.page_of_browser.get(&browser).copied() {
            if let Some(known) = self.pages.get_mut(&page) {
                known.observer = None;
            }
            self.link.send(&FromEngine::PageOpened { page, target });
        }
    }

    fn closed(&mut self, browser: i64) -> Closed {
        filters::reset(browser);
        let Some(tab) = self.tabs.remove(&browser) else {
            if let Some(page) = self.page_of_browser.remove(&browser) {
                self.pages.remove(&page);
            }
            return Closed {
                show: None,
                end: self.ended(),
            };
        };
        self.frames.retain(|_, (tab, _)| *tab != browser);
        let in_window = |id: &i64| {
            self.tabs
                .get(id)
                .is_some_and(|other| other.window == tab.window)
        };
        let next = tab.opener.filter(in_window).or_else(|| {
            self.tabs
                .iter()
                .rev()
                .find(|(_, other)| other.window == tab.window)
                .map(|(id, _)| *id)
        });
        let mut gone = false;
        let mut changed = false;
        let mut show = None;
        if let Some(window) = self.windows.get_mut(&tab.window) {
            if window.focus.active == Some(browser) {
                window.focus.active = next;
                window.shared.sound.retire();
                changed = true;
                if !window.closing {
                    show = next;
                }
            }
            let capturing = window
                .shared
                .capture
                .borrow()
                .as_ref()
                .is_some_and(|capture| capture.tab == browser);
            if capturing {
                self.link.stop(tab.window, false);
                window.shared.capture.borrow_mut().take();
            }
            gone = window.closing && next.is_none();
        }
        if gone {
            self.windows.remove(&tab.window);
        }
        if changed {
            self.report();
        } else {
            self.report_soon();
        }
        Closed {
            show,
            end: self.ended(),
        }
    }

    fn ended(&self) -> bool {
        self.quitting && self.tabs.is_empty() && self.page_of_browser.is_empty()
    }

    fn close_window(&mut self, window: i64) -> Vec<Browser> {
        let Some(known) = self.windows.get_mut(&window) else {
            return Vec::new();
        };
        known.closing = true;
        known.shared.sound.retire();
        self.link.stop(window, false);
        self.link.stop(window, true);
        self.link.forget_layer(window);
        known.shared.capture.borrow_mut().take();
        known.shared.layer.borrow_mut().take();
        let browsers = self.browsers_of(window);
        if browsers.is_empty() {
            self.windows.remove(&window);
        }
        self.report_soon();
        browsers
    }

    fn close_page(&mut self, page: i64) -> Option<Browser> {
        let known = self.pages.get_mut(&page)?;
        known.closing = true;
        known.browser.clone()
    }

    pub(crate) fn title(&mut self, browser: i64, title: String) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.title != title
        {
            tab.title = title;
            self.report_soon();
        }
    }

    pub(crate) fn address(&mut self, browser: i64, address: String) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.address != address
        {
            tab.address = address;
            self.report_soon();
        }
    }

    pub(crate) fn icon_named(&mut self, browser: i64, address: &str) -> bool {
        let Some(tab) = self.tabs.get_mut(&browser) else {
            return false;
        };
        if tab.icon == address {
            return false;
        }
        address.clone_into(&mut tab.icon);
        if address.is_empty() {
            self.link.send(&FromEngine::Icon {
                tab: browser,
                png: String::new(),
            });
        }
        !address.is_empty()
    }

    pub(crate) fn icon(&mut self, browser: i64, address: &str, png: &[u8]) {
        if self
            .tabs
            .get(&browser)
            .is_some_and(|tab| tab.icon == address)
        {
            if self.changed {
                self.report();
            }
            let png = STANDARD.encode(png);
            self.link.send(&FromEngine::Icon {
                tab: browser,
                png: if png.len() <= MOST_ICON {
                    png
                } else {
                    String::new()
                },
            });
        }
    }

    /// A person closes this tab, and its page has not asked to stay.
    fn closing(&self, tab: i64) -> bool {
        self.tabs.get(&tab).is_some_and(|tab| tab.closing)
    }

    fn reloads(&mut self, browser: i64, now: Instant) -> bool {
        let Some(tab) = self.tabs.get_mut(&browser) else {
            return false;
        };
        let again = tab
            .ended
            .is_none_or(|ended| now.duration_since(ended) >= RELOAD_WAIT);
        tab.ended = Some(now);
        again
    }

    pub(crate) fn dialog_opened(
        &mut self,
        tab: i64,
        mut dialog: Dialog,
        callback: JsdialogCallback,
    ) -> bool {
        let windows = &self.windows;
        let Some(asking) = self.tabs.get_mut(&tab).filter(|tab| {
            tab.dialog.is_none()
                && windows
                    .get(&tab.window)
                    .is_some_and(|window| !window.closing)
        }) else {
            return false;
        };
        self.dialogs += 1;
        dialog.id = self.dialogs.to_string();
        asking.dialog = Some(PendingDialog { dialog, callback });
        if std::mem::take(&mut asking.closing) {
            post(ToEngine::Activate { tab });
        }
        self.report_soon();
        true
    }

    pub(crate) fn take_dialog(&mut self, tab: i64, id: Option<&str>) -> Option<JsdialogCallback> {
        let asked = &mut self.tabs.get_mut(&tab)?.dialog;
        let pending = asked.take_if(|pending| id.is_none_or(|id| pending.dialog.id == id))?;
        self.report_soon();
        Some(pending.callback)
    }

    pub(crate) fn loading(&mut self, browser: i64, loading: bool) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.loading != loading
        {
            tab.loading = loading;
            self.report_soon();
        }
    }

    pub(crate) fn navigation_started(&mut self, browser: i64) -> Option<bool> {
        let tab = self.tabs.get(&browser)?;
        let window = self.windows.get(&tab.window)?;
        let active = !window.closing && window.focus.active == Some(browser);
        self.report_soon();
        Some(active)
    }

    pub(crate) fn shape(&mut self, browser: i64, shape: &str) {
        if let Some(tab) = self.tabs.get_mut(&browser)
            && tab.shape != shape
        {
            shape.clone_into(&mut tab.shape);
            self.link.send(&FromEngine::Shape {
                tab: browser,
                shape: shape.to_owned(),
            });
        }
    }

    pub(crate) fn context(&self, browser: i64, selection: String, link: Option<String>) {
        if self.tabs.contains_key(&browser) {
            self.link.send(&FromEngine::Context {
                tab: browser,
                selection,
                link,
            });
        }
    }

    pub(crate) fn page_said(&mut self, browser: i64, frame: String, said: &str) {
        if !self.tabs.contains_key(&browser) {
            return;
        }
        let Ok(said) = serde_json::from_str::<renderer::Said>(said) else {
            return;
        };
        let report = match said {
            renderer::Said::Menu { menu, items } => FromEngine::Menu {
                tab: browser,
                frame: self.frame_handle(browser, frame),
                menu,
                items: items
                    .into_iter()
                    .map(|item| MenuItem {
                        label: item.label,
                        enabled: item.enabled,
                        chosen: item.chosen,
                    })
                    .collect(),
            },
            renderer::Said::Copied { text } => FromEngine::Copied { tab: browser, text },
        };
        self.link.send(&report);
    }

    fn frame_handle(&mut self, browser: i64, frame: String) -> i64 {
        let place = (browser, frame);
        let known = self.frames.iter().find(|(_, known)| **known == place);
        if let Some((handle, _)) = known {
            return *handle;
        }
        let handle = self.next_frame;
        self.next_frame += 1;
        self.frames.insert(handle, place);
        handle
    }
}

struct Closed {
    show: Option<i64>,
    end: bool,
}
