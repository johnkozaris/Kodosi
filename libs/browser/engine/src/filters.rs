use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex, OnceLock, PoisonError, RwLock},
};

use adblock::{
    Engine,
    engine::DeserializationError,
    request::{Request as Asked, RequestError},
};
use cef::*;
use shared_browser::adblock::{normalize_host, page_host};

struct Config {
    enabled: bool,
    excluded: HashSet<String>,
}

static FILTERS: OnceLock<Engine> = OnceLock::new();
static CONFIG: LazyLock<RwLock<Config>> = LazyLock::new(|| {
    RwLock::new(Config {
        enabled: true,
        excluded: HashSet::new(),
    })
});
static BLOCKED: LazyLock<Mutex<HashMap<i64, u32>>> = LazyLock::new(Mutex::default);

const KINDS: [(ResourceType, &str); 18] = [
    (ResourceType::SUB_FRAME, "subdocument"),
    (ResourceType::NAVIGATION_PRELOAD_SUB_FRAME, "subdocument"),
    (ResourceType::STYLESHEET, "stylesheet"),
    (ResourceType::SCRIPT, "script"),
    (ResourceType::WORKER, "script"),
    (ResourceType::SHARED_WORKER, "script"),
    (ResourceType::SERVICE_WORKER, "script"),
    (ResourceType::IMAGE, "image"),
    (ResourceType::FAVICON, "image"),
    (ResourceType::FONT_RESOURCE, "font"),
    (ResourceType::OBJECT, "object"),
    (ResourceType::PLUGIN_RESOURCE, "object"),
    (ResourceType::MEDIA, "media"),
    (ResourceType::XHR, "xmlhttprequest"),
    (ResourceType::PING, "ping"),
    (ResourceType::CSP_REPORT, "csp_report"),
    (ResourceType::SUB_RESOURCE, "other"),
    (ResourceType::PREFETCH, "other"),
];

/// Install the rules before Chromium can start the first navigation.
pub(crate) fn load() -> Result<(), DeserializationError> {
    // The engine can read its index in place when it starts on an eight-byte boundary.
    #[repr(C, align(8))]
    struct Aligned<T>(T);
    static RULES: &[u8] = &Aligned(*include_bytes!(concat!(env!("OUT_DIR"), "/filters.dat"))).0;
    let mut engine = Engine::default();
    // SAFETY: The bytes are part of this executable. They never change or move.
    unsafe { engine.deserialize_from_owner(RULES) }?;
    drop(FILTERS.set(engine));
    Ok(())
}

fn kind(resource: ResourceType) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(known, _)| *known == resource)
        .map(|(_, kind)| *kind)
}

pub(crate) fn configure(enabled: bool, excluded: Vec<String>) {
    let mut config = CONFIG.write().unwrap_or_else(PoisonError::into_inner);
    config.enabled = enabled;
    config.excluded = excluded
        .into_iter()
        .filter_map(|host| normalize_host(&host))
        .collect();
}

pub(crate) fn reset(tab: i64) {
    BLOCKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&tab);
}

pub(crate) fn blocked(tab: i64) -> u32 {
    BLOCKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&tab)
        .copied()
        .unwrap_or(0)
}

fn record_blocked(tab: i64) {
    let mut counts = BLOCKED.lock().unwrap_or_else(PoisonError::into_inner);
    let count = counts.entry(tab).or_insert(0);
    *count = count.saturating_add(1);
}

fn allows_page(page: &str) -> bool {
    let config = CONFIG.read().unwrap_or_else(PoisonError::into_inner);
    if !config.enabled {
        return true;
    }
    !config.excluded.is_empty()
        && page_host(page).is_some_and(|host| config.excluded.contains(&host))
}

pub(crate) fn blocks_request(
    browser: Option<&mut Browser>,
    request: Option<&mut Request>,
    origin: Option<&CefString>,
) -> bool {
    let (Some(browser), Some(request)) = (browser, request) else {
        return false;
    };
    let Some(kind) = kind(request.resource_type()) else {
        return false;
    };
    blocks(browser, kind, origin, || {
        (
            CefString::from(&request.url()).to_string(),
            CefString::from(&request.method()).to_string(),
        )
    })
}

pub(crate) fn blocks_popup(browser: &Browser, target: &CefString) -> bool {
    blocks(browser, "popup", None, || {
        (target.to_string(), "GET".to_owned())
    })
}

fn blocks(
    browser: &Browser,
    kind: &str,
    origin: Option<&CefString>,
    request: impl FnOnce() -> (String, String),
) -> bool {
    let Some(filters) = FILTERS.get() else {
        return false;
    };
    let page = origin
        .map(ToString::to_string)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .unwrap_or_else(|| {
            browser
                .main_frame()
                .map_or_default(|frame| CefString::from(&frame.url()).to_string())
        });
    if allows_page(&page) {
        return false;
    }
    let (url, method) = request();
    let asked = match Asked::new(&url, &page, kind, &method) {
        // A tab can make requests before its first navigation leaves about:blank.
        Err(RequestError::SourceHostnameParseError) => Asked::new(&url, "", kind, &method),
        result => result,
    };
    let blocked = asked.is_ok_and(|asked| filters.check_network_request(&asked).should_block());
    if blocked {
        record_blocked(i64::from(browser.identifier()));
        crate::engine::blocked_soon();
    }
    blocked
}

pub(crate) fn blocker() -> ResourceRequestHandler {
    BlockerBuilder::new()
}

wrap_resource_request_handler! {
    struct BlockerBuilder;

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            ReturnValue::CANCEL
        }
    }
}
