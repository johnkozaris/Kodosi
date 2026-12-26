//! What the host asks of the browser, and what becomes of its pages.

use std::{os::raw::c_int, rc::Rc, time::Instant};

use cef::*;
use shared_browser::link::{FromEngine, Pages, ToEngine};
use stream::{EncoderCommand, Size};
use stream_encode::{Encoder, Settings};

use super::{
    Origin, Page, SEEN_FRAME_RATE, Window,
    focus::{Focus, show_tab},
    later, repaint,
    shared::{Capture, Shared},
    with,
};
use crate::{client, filters, layer::Layer, renderer};

const CLOSE_LIMIT_MS: i64 = 2000;
const QUIT_LIMIT_MS: i64 = 3000;
const SETTLE_LIMIT_MS: i64 = 1000;
const PAGE_SCALE: f32 = 1.0;
pub(crate) const OPAQUE_WHITE: u32 = 0xFFFF_FFFF;
const UNSEEN_FRAME_RATE: c_int = 4;

pub(super) fn run(command: ToEngine) {
    match command {
        ToEngine::OpenWindow {
            window,
            pages,
            size,
        } => open_window(window, &pages, size),
        ToEngine::Resize { window, size } => resize(window, size),
        ToEngine::Listen {
            window,
            selection,
            stream,
        } => {
            with(|engine| {
                if let Some(known) = engine.windows.get(&window)
                    && !known.closing
                    && let Some(tab) = known.focus.active
                {
                    known
                        .shared
                        .sound
                        .listen(window, tab, selection, stream, &engine.link.sound);
                }
            });
        }
        ToEngine::Capture {
            window,
            tab,
            settings,
        } => capture(window, tab, settings),
        ToEngine::Encoder { window, command } => update_encoder(window, &command),
        ToEngine::Stop { window } => {
            with(|engine| {
                engine.link().stop(window, false);
                if let Some(shared) = engine.shared_of(window) {
                    shared.capture.borrow_mut().take();
                }
            });
            draw_rate(window);
        }
        ToEngine::Layer { window, tab } => layer(window, tab),
        ToEngine::Still { window } => still(window),
        ToEngine::Activate { tab } => activate(tab),
        ToEngine::NewTab {
            window,
            address,
            ask,
        } => new_tab(window, &address, ask),
        ToEngine::CloseTab { tab } => close_tab(tab),
        ToEngine::Dialog {
            tab,
            id,
            accept,
            text,
        } => answer_dialog(tab, id.as_deref(), accept, text.as_deref()),
        ToEngine::CloseWindow { window } => {
            for browser in with(|engine| engine.close_window(window)).unwrap_or_default() {
                close(Some(browser));
            }
        }
        ToEngine::Pick {
            tab,
            frame,
            menu,
            choice,
        } => pick(tab, frame, menu, choice),
        ToEngine::OpenPage {
            page,
            width,
            height,
        } => open_page(page, width, height),
        ToEngine::ResizePage {
            page,
            width,
            height,
        } => resize_page(page, width, height),
        ToEngine::ClosePage { page } => close(with(|engine| engine.close_page(page)).flatten()),
        ToEngine::Adblock { enabled, excluded } => filters::configure(enabled, excluded),
        ToEngine::Back { tab } => on_page(tab, Browser::go_back),
        ToEngine::Forward { tab } => on_page(tab, Browser::go_forward),
        ToEngine::Reload { tab } => on_page(tab, Browser::reload),
        ToEngine::Quit => quit(),
    }
}

fn on_page(tab: i64, act: impl FnOnce(&Browser)) {
    if let Some(browser) = with(|engine| engine.browser_of(tab)).flatten() {
        act(&browser);
    }
}

fn open_window(window: i64, pages: &Pages, size: Size) {
    let made = with(|engine| {
        if engine.quitting || engine.windows.contains_key(&window) {
            return None;
        }
        let shared = Shared::new(size);
        let mut focus = Focus::default();
        let front = focus.request();
        engine.windows.insert(
            window,
            Window {
                shared: shared.clone(),
                focus,
                closing: false,
            },
        );
        Some((shared, front))
    })
    .flatten();
    if let Some((shared, front)) = made {
        for (at, address) in pages.addresses.iter().enumerate() {
            let focus = (at == pages.front).then_some(front);
            open_tab(window, address, None, focus, shared.clone());
        }
    }
}

fn resize(window: i64, size: Size) {
    let browsers = with(|engine| {
        let shared = engine.shared_of(window)?;
        let started = Instant::now();
        if shared.resize(size, started) {
            let waits = later(SETTLE_LIMIT_MS, move || {
                repaint(|engine| {
                    let window = engine.windows.get(&window)?;
                    let late = window.shared.finish_resize(started) && window.shared.seen();
                    engine.browser_of(window.focus.active.filter(|_| late)?)
                });
            });
            if !waits {
                shared.finish_resize(started);
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(layer) = shared.layer.borrow().as_ref() {
            layer.resize(size);
        }
        Some(engine.browsers_of(window))
    })
    .flatten()
    .unwrap_or_default();
    for browser in browsers {
        if let Some(host) = browser.host() {
            host.notify_screen_info_changed();
            host.was_resized();
        }
    }
}

fn capture(window: i64, tab: i64, settings: Settings) {
    let started = with(|engine| {
        let shared = engine.shared_of(window)?;
        let pictures = engine.link().pictures(window, tab, false)?;
        let encoder = Encoder::new(settings, pictures);
        *shared.capture.borrow_mut() = Some(Capture { tab, encoder });
        Some(tab)
    });
    draw_rate(window);
    repaint(|engine| engine.browser_of(started.flatten()?));
}

fn update_encoder(window: i64, command: &EncoderCommand) {
    repaint(|engine| {
        let shared = engine.shared_of(window)?;
        let tab = {
            let mut active = shared.capture.borrow_mut();
            let capture = active.as_mut()?;
            capture.encoder.command(command);
            capture.tab
        };
        match command {
            EncoderCommand::Keyframe | EncoderCommand::Recover => {
                engine.browser_of(tab).filter(|_| !shared.waits_for_page())
            }
            EncoderCommand::Settings(_) | EncoderCommand::Held(_) => None,
        }
    });
}

pub(super) fn draw_rate(window: i64) {
    let Some((browser, seen)) = with(|engine| {
        let window = engine.windows.get(&window)?;
        Some((
            engine.browser_of(window.focus.active?)?,
            window.shared.seen(),
        ))
    })
    .flatten() else {
        return;
    };
    let rate = if seen {
        SEEN_FRAME_RATE
    } else {
        UNSEEN_FRAME_RATE
    };
    if let Some(host) = browser.host() {
        host.set_windowless_frame_rate(rate);
    }
}

fn layer(window: i64, tab: Option<i64>) {
    let shown = with(|engine| {
        engine.link().stop(window, true);
        let shared = engine.shared_of(window)?;
        let mut layer = shared.layer.borrow_mut();
        if layer.is_none() && tab.is_some() {
            match Layer::new(window, engine.link().clone()) {
                Ok(made) => *layer = Some(made),
                Err(problem) => {
                    engine.link().send(&FromEngine::NoLayer { window, problem });
                    return None;
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        if tab.is_none() {
            engine.link().forget_layer(window);
            layer.take();
            return None;
        }
        layer.as_mut()?.select(tab);
        tab
    });
    draw_rate(window);
    repaint(|engine| engine.browser_of(shown.flatten()?));
}

#[cfg(target_os = "macos")]
fn still(window: i64) {
    with(|engine| {
        let shared = engine.shared_of(window)?;
        shared.layer.borrow_mut().as_mut()?.want_still();
        Some(())
    });
}

#[cfg(not(target_os = "macos"))]
fn still(_window: i64) {}

fn activate(tab: i64) {
    let change = with(|engine| {
        let window = engine.tabs.get(&tab)?.window;
        let known = engine.windows.get_mut(&window)?;
        let change = known.focus.select(tab);
        if change.show.is_some() {
            known.shared.sound.retire();
            engine.report();
        }
        Some(change)
    });
    if let Some(change) = change.flatten() {
        change.apply();
    }
}

fn new_tab(window: i64, address: &str, ask: i64) {
    let shared = with(|engine| {
        let known = engine
            .windows
            .get_mut(&window)
            .filter(|known| !known.closing)?;
        Some((known.shared.clone(), known.focus.request()))
    })
    .flatten();
    if let Some((shared, focus)) = shared {
        open_tab(window, address, Some(ask), Some(focus), shared);
    }
}

fn answer_dialog(tab: i64, id: Option<&str>, accept: bool, text: Option<&str>) {
    if let Some(callback) = with(|engine| engine.take_dialog(tab, id)).flatten() {
        callback.cont(
            c_int::from(accept),
            Some(&CefString::from(text.unwrap_or_default())),
        );
    }
}

fn pick(tab: i64, frame: i64, menu: u32, choice: Option<u32>) {
    let target = with(|engine| {
        let (owner, frame) = engine.frames.get(&frame)?.clone();
        (owner == tab).then_some(())?;
        Some((engine.browser_of(tab)?, frame))
    })
    .flatten();
    if let Some((browser, frame)) = target {
        renderer::pick(&browser, &frame, menu, choice);
    }
}

fn quit() {
    let browsers = with(|engine| {
        engine.quitting = true;
        engine
            .tabs
            .values()
            .map(|tab| tab.browser.clone())
            .chain(
                engine
                    .pages
                    .values()
                    .filter_map(|page| page.browser.clone()),
            )
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if browsers.is_empty() {
        quit_message_loop();
        return;
    }
    later(QUIT_LIMIT_MS, quit_message_loop);
    for browser in browsers {
        close(Some(browser));
    }
}

fn open_tab(window: i64, address: &str, ask: Option<i64>, focus: Option<u64>, shared: Rc<Shared>) {
    let origin = Origin::Tab {
        window,
        opener: None,
        ask,
        focus,
    };
    create_tab(origin, shared, &CefString::from(address));
}

pub(crate) fn create_tab(origin: Origin, shared: Rc<Shared>, address: &CefString) -> c_int {
    let mut client = client::new(origin, shared);
    browser_host_create_browser(
        Some(&window_info()),
        Some(&mut client),
        Some(address),
        Some(&browser_settings()),
        None,
        None,
    )
}

fn page_size(width: u32, height: u32) -> Size {
    Size {
        width,
        height,
        scale: PAGE_SCALE,
    }
}

fn open_page(page: i64, width: u32, height: u32) {
    let shared = Shared::new(page_size(width, height));
    let context = with(|engine| {
        if engine.quitting {
            return None;
        }
        engine.pages.insert(
            page,
            Page {
                browser: None,
                observer: None,
                shared: shared.clone(),
                closing: false,
            },
        );
        if engine.page_context.is_none() {
            engine.page_context =
                request_context_create_context(Some(&RequestContextSettings::default()), None);
        }
        engine.page_context.clone()
    })
    .flatten();
    let mut client = client::new(Origin::Page { page }, shared);
    let mut extra = dictionary_value_create();
    if let Some(extra) = extra.as_mut() {
        extra.set_bool(Some(&CefString::from(renderer::HOST_PAGE)), 1);
    }
    let started = context.is_some_and(|mut context| {
        browser_host_create_browser(
            Some(&window_info()),
            Some(&mut client),
            Some(&CefString::from("about:blank")),
            Some(&browser_settings()),
            extra.as_mut(),
            Some(&mut context),
        ) == 1
    });
    if !started {
        with(|engine| engine.pages.remove(&page));
    }
}

fn resize_page(page: i64, width: u32, height: u32) {
    let browser = with(|engine| {
        let page = engine.pages.get(&page)?;
        page.shared.size.set(page_size(width, height));
        page.browser.clone()
    })
    .flatten();
    if let Some(host) = browser.and_then(|browser| browser.host()) {
        host.was_resized();
    }
}

pub(crate) fn window_info() -> WindowInfo {
    WindowInfo {
        windowless_rendering_enabled: 1,
        shared_texture_enabled: c_int::from(cfg!(target_os = "macos")),
        ..Default::default()
    }
}

fn browser_settings() -> BrowserSettings {
    BrowserSettings {
        windowless_frame_rate: SEEN_FRAME_RATE,
        background_color: OPAQUE_WHITE,
        ..Default::default()
    }
}

/// A page with unsaved changes can ask to stay. Chromium waits for its answer without end while the host is
/// attached to it, so a frozen page loses its process.
fn close_tab(tab: i64) {
    let known = with(|engine| {
        engine.tabs.get_mut(&tab)?.closing = true;
        Some(())
    });
    if known.flatten().is_some() {
        call_page(tab, "Page.close");
        later(CLOSE_LIMIT_MS, move || {
            if with(|engine| engine.closing(tab)).unwrap_or(false) {
                call_page(tab, "Page.crash");
            }
        });
    }
}

fn call_page(tab: i64, method: &str) {
    let call = with(|engine| Some((engine.browser_of(tab)?, engine.message_id())));
    if let Some((browser, message)) = call.flatten()
        && let Some(host) = browser.host()
    {
        host.execute_dev_tools_method(message, Some(&method.into()), None);
    }
}

fn close(browser: Option<Browser>) {
    if let Some(host) = browser.and_then(|browser| browser.host()) {
        host.close_browser(1);
    }
}

pub(crate) fn after_created(browser: &mut Browser, origin: Origin) {
    let Some(message) = with(|engine| engine.created(browser, origin)) else {
        return;
    };
    let Some((message, change)) = message else {
        close(Some(browser.clone()));
        return;
    };
    let id = i64::from(browser.identifier());
    if matches!(origin, Origin::Tab { .. }) {
        change.apply();
    }
    let Some(host) = browser.host() else {
        return;
    };
    let mut observer = client::target_observer();
    let registration = host.add_dev_tools_message_observer(Some(&mut observer));
    with(|engine| engine.observing(id, registration));
    host.execute_dev_tools_method(message, Some(&"Target.getTargetInfo".into()), None);
}

pub(crate) fn page_process_ended(browser: &Browser) {
    let id = i64::from(browser.identifier());
    if with(|engine| engine.closing(id)).unwrap_or(false) {
        close(Some(browser.clone()));
    } else if with(|engine| engine.reloads(id, Instant::now())).unwrap_or(false) {
        browser.reload();
    }
}

pub(crate) fn before_close(browser: &Browser) {
    let id = i64::from(browser.identifier());
    let Some(closed) = with(|engine| engine.closed(id)) else {
        return;
    };
    if let Some(tab) = closed.show {
        show_tab(tab);
    }
    if closed.end {
        quit_message_loop();
    }
}
