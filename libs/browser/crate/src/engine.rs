use std::{
    collections::{HashMap, hash_map::Entry},
    mem::DropGuard,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use serde_json::json;
use stream::{Codec, Size, pipe::Steps};
use tokio::{
    process::{Child, Command},
    sync::{Notify, OwnedRwLockReadGuard, RwLock, mpsc, oneshot, watch},
};

use crate::{
    Error, Privacy,
    devtools::{self, Devtools},
    link::{EngineTab, FromEngine, ToEngine},
    socket::{Report, Socket},
    window::Live,
};

const START_LIMIT: Duration = Duration::from_secs(30);
pub(crate) const ATTACH_LIMIT: Duration = Duration::from_secs(5);
/// The browser takes each command at once, so one that leaves this many waiting hangs.
const COMMANDS: usize = 4096;
const REPORTS: usize = 256;
const QUIT_LIMIT: Duration = Duration::from_secs(5);
const LINK_FILE: &str = "link.json";
const BUNDLE_PROGRAM: &str = "Contents/MacOS/Kodosi Browser";

/// Who gets what the browser says.
#[derive(Default)]
struct Routes {
    windows: HashMap<i64, Steps<Live>>,
    /// The tabs of every window, as the browser listed them last.
    tabs: Vec<EngineTab>,
    /// The session of each page, or nothing while it starts.
    sessions: HashMap<String, Option<String>>,
    /// The window that each download belongs to.
    downloads: HashMap<String, i64>,
    /// Pages of the host itself: who waits until one is open, and who hears its events.
    opening: HashMap<i64, oneshot::Sender<String>>,
    pages: HashMap<String, mpsc::UnboundedSender<devtools::Event>>,
}

impl Routes {
    fn tab_of(&self, target: &str) -> Option<&EngineTab> {
        let mut tabs = self.tabs.iter();
        tabs.find(|tab| tab.target.as_deref() == Some(target))
    }

    fn target_of(&self, session: &str) -> Option<&str> {
        let mut sessions = self.sessions.iter();
        let (target, _) = sessions.find(|(_, known)| known.as_deref() == Some(session))?;
        Some(target)
    }

    fn window_of(&self, tab: i64) -> Option<i64> {
        let mut tabs = self.tabs.iter();
        tabs.find(|known| known.id == tab).map(|tab| tab.window)
    }
}

pub(crate) struct OpenedPage {
    pub page: i64,
    pub session: String,
    pub events: mpsc::UnboundedReceiver<devtools::Event>,
}

/// One browser process with one profile, and the windows and pages in it.
pub(crate) struct Engine {
    pub(crate) process: Option<u32>,
    pub(crate) devtools: Devtools,
    pub(crate) encodable: Vec<Codec>,
    commands: mpsc::Sender<ToEngine>,
    users: Arc<RwLock<()>>,
    routes: Mutex<Routes>,
    placed: watch::Sender<()>,
    stopped: watch::Sender<bool>,
    life: Life,
    downloads: PathBuf,
    next: AtomicI64,
}

impl Engine {
    pub(crate) async fn start(
        program: &Path,
        profiles: &Path,
        profile: &str,
        system_keychain: bool,
        privacy: &Privacy,
    ) -> Result<Arc<Self>, Error> {
        let folder = profiles.join(profile);
        tokio::fs::create_dir_all(&folder).await?;
        let socket = Socket::open().await?;
        let link = folder.join(LINK_FILE);
        socket.write_address(&link).await?;
        let mut process = launch(
            program,
            &arguments(&folder, &link, system_keychain, privacy),
        )?;
        let (link, devtools) = tokio::select! {
            connected = socket.connected() => connected?,
            status = process.wait() => return Err(Error::Engine(ended(status?))),
        };
        let process_id = process.id();
        let life = Life::of(process);
        let (devtools, events) = Devtools::over(devtools, Arc::clone(&life.0));
        let downloads = folder.join("downloads");
        tokio::fs::create_dir_all(&downloads).await?;
        devtools
            .call(
                "Browser.setDownloadBehavior",
                json!({
                    "behavior": "allowAndName",
                    "downloadPath": downloads,
                    "eventsEnabled": true,
                }),
                None,
            )
            .await?;
        let (commands, waiting) = mpsc::channel(COMMANDS);
        let (reports_in, mut reports) = mpsc::channel(REPORTS);
        tokio::spawn(Socket::carry(link, waiting, reports_in));
        let Some(Report::Said(FromEngine::Encodes { codecs })) =
            tokio::time::timeout(START_LIMIT, reports.recv())
                .await
                .map_err(|_| Error::Engine("the browser did not finish starting".to_owned()))?
        else {
            return Err(Error::Engine(
                "the browser did not say what it encodes".to_owned(),
            ));
        };
        let mut engine = Self::new(devtools, codecs, commands, life);
        (engine.process, engine.downloads) = (process_id, downloads);
        let engine = Arc::new(engine);
        tokio::spawn(Arc::clone(&engine).follow(events, reports));
        Ok(engine)
    }

    fn new(
        devtools: Devtools,
        encodable: Vec<Codec>,
        commands: mpsc::Sender<ToEngine>,
        life: Life,
    ) -> Self {
        Self {
            process: None,
            devtools,
            encodable,
            commands,
            users: Arc::default(),
            routes: Mutex::default(),
            placed: watch::Sender::new(()),
            stopped: watch::Sender::new(false),
            life,
            downloads: PathBuf::new(),
            next: AtomicI64::new(1),
        }
    }

    /// A browser without a process, and what it would hear.
    #[cfg(test)]
    pub(crate) fn idle() -> (Arc<Self>, mpsc::Receiver<ToEngine>, mpsc::Receiver<String>) {
        let (commands, heard) = mpsc::channel(COMMANDS);
        let (devtools, messages) = Devtools::idle();
        let life = Life(Arc::default());
        let engine = Self::new(devtools, vec![Codec::H264], commands, life);
        (Arc::new(engine), heard, messages)
    }

    pub(crate) fn command(&self, command: ToEngine) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.commands.try_send(command) {
            tracing::warn!("the browser takes no commands, so it is killed");
            self.life.0.notify_one();
        }
    }

    pub(crate) fn stopped(&self) -> watch::Receiver<bool> {
        self.stopped.subscribe()
    }

    pub(crate) fn is_stopped(&self) -> bool {
        *self.stopped.borrow()
    }

    // Hold from lookup until a window/page is registered or a profile operation finishes.
    pub(crate) async fn acquire(&self) -> OwnedRwLockReadGuard<()> {
        Arc::clone(&self.users).read_owned().await
    }

    fn routes(&self) -> MutexGuard<'_, Routes> {
        self.routes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn number(&self) -> i64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Hears when tabs come, change or go, and when the page of one can be used.
    pub(crate) fn placed(&self) -> watch::Receiver<()> {
        self.placed.subscribe()
    }

    pub(crate) fn session_of(&self, target: &str) -> Option<String> {
        self.routes().sessions.get(target)?.clone()
    }

    pub(crate) fn window_of(&self, target: &str) -> Option<i64> {
        self.routes().tab_of(target).map(|tab| tab.window)
    }

    pub(crate) fn tab_of(&self, target: &str) -> Option<i64> {
        self.routes().tab_of(target).map(|tab| tab.id)
    }

    pub(crate) fn active_target(&self, window: i64) -> Option<String> {
        let routes = self.routes();
        let mut tabs = routes.tabs.iter();
        let front = tabs.find(|tab| tab.window == window && tab.selection.is_some())?;
        front.target.clone()
    }

    pub(crate) fn open_window(&self, address: &str, size: Size, live: Steps<Live>) -> i64 {
        let window = self.number();
        self.routes().windows.insert(window, live);
        self.command(ToEngine::OpenWindow {
            window,
            address: address.to_owned(),
            size,
        });
        window
    }

    /// The tab that comes of it carries this number.
    pub(crate) fn open_tab(&self, window: i64, address: &str) -> i64 {
        let ask = self.number();
        self.command(ToEngine::NewTab {
            window,
            address: address.to_owned(),
            ask,
        });
        ask
    }

    /// The page of the tab that was asked for, once it is there.
    pub(crate) async fn opened(&self, ask: i64) -> Option<String> {
        let mut placed = self.placed();
        let target = || {
            let routes = self.routes();
            let tab = routes.tabs.iter().find(|tab| tab.ask == Some(ask))?;
            tab.target.clone()
        };
        tokio::time::timeout(ATTACH_LIMIT, async {
            loop {
                if let Some(target) = target() {
                    return Some(target);
                }
                placed.changed().await.ok()?;
            }
        })
        .await
        .ok()?
    }

    pub(crate) async fn open_page(&self, width: u32, height: u32) -> Result<OpenedPage, Error> {
        let page = self.number();
        let (named, target) = oneshot::channel();
        self.routes().opening.insert(page, named);
        let opening = DropGuard::new(page, |page| {
            self.routes().opening.remove(&page);
            self.command(ToEngine::ClosePage { page });
        });
        self.command(ToEngine::OpenPage {
            page,
            width,
            height,
        });
        let target = tokio::time::timeout(ATTACH_LIMIT, target)
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| Error::Engine("the page did not open".to_owned()))?;
        let session = self
            .attach(&target)
            .await
            .ok_or_else(|| Error::Engine("the page did not attach".to_owned()))?;
        let (sender, events) = mpsc::unbounded_channel();
        {
            let mut routes = self.routes();
            if routes.target_of(&session) != Some(&target) {
                return Err(Error::Stopped);
            }
            routes.pages.insert(session.clone(), sender);
        }
        self.devtools.send(
            "Emulation.setFocusEmulationEnabled",
            &json!({ "enabled": true }),
            Some(&session),
        );
        DropGuard::dismiss(opening);
        Ok(OpenedPage {
            page,
            session,
            events,
        })
    }

    pub(crate) fn forget_page(&self, page: i64, session: &str) {
        self.routes().pages.remove(session);
        self.command(ToEngine::ClosePage { page });
    }

    pub(crate) async fn window_closed(&self, window: i64) {
        self.routes().windows.remove(&window);
        self.stop_if_idle().await;
    }

    pub(crate) async fn stop_if_idle(&self) {
        let Ok(_idle) = self.users.try_write() else {
            return;
        };
        let idle = {
            let routes = self.routes();
            routes.windows.is_empty() && routes.pages.is_empty()
        };
        if idle {
            self.stop().await;
        }
    }

    pub(crate) async fn stop(&self) {
        if self.is_stopped() {
            return;
        }
        let mut stopped = self.stopped();
        self.command(ToEngine::Quit);
        if tokio::time::timeout(QUIT_LIMIT, stopped.wait_for(|stopped| *stopped))
            .await
            .is_err()
        {
            tracing::warn!("the browser did not quit in time, so it is killed");
            self.life.0.notify_one();
        }
        self.stopped.send_replace(true);
    }

    pub(crate) fn download_path(&self, guid: &str) -> PathBuf {
        self.downloads.join(guid)
    }

    /// CEF's browser-wide auto-attach pauses popups and misses pages that the engine opens.
    async fn attach(&self, target: &str) -> Option<String> {
        self.routes().sessions.entry(target.to_owned()).or_default();
        let answer = self
            .devtools
            .call(
                "Target.attachToTarget",
                json!({ "targetId": target, "flatten": true }),
                None,
            )
            .await;
        let answer = answer.unwrap_or_default();
        let session = answer["sessionId"].as_str();
        match session {
            Some(session) => self.attached(target, session),
            None => drop(self.routes().sessions.remove(target)),
        }
        session.map(str::to_owned)
    }

    /// The page can be used in this session, also when both ways to hear of it say so.
    pub(crate) fn attached(&self, target: &str, session: &str) {
        let session = session.to_owned();
        {
            let mut routes = self.routes();
            let known = routes.sessions.entry(target.to_owned()).or_default();
            match known.replace(session.clone()) {
                Some(earlier) if earlier == session => return,
                Some(earlier) => drop(routes.pages.remove(&earlier)),
                None => {}
            }
        }
        for (method, params) in [
            ("Page.enable", json!({})),
            (
                "Page.setInterceptFileChooserDialog",
                json!({ "enabled": true }),
            ),
            // Windowless CEF 158 opens an invisible WebAuthn modal that locks page input; suppress its UI.
            ("WebAuthn.enable", json!({ "enableUI": false })),
        ] {
            self.devtools.send(method, &params, Some(&session));
        }
        self.placed.send_replace(());
    }

    async fn follow(
        self: Arc<Self>,
        mut events: mpsc::UnboundedReceiver<devtools::Event>,
        mut reports: mpsc::Receiver<Report>,
    ) {
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => drop(self.heard(event).await),
                    None => break,
                },
                Some(report) = reports.recv() => self.report(report).await,
            }
        }
        self.routes().pages.clear();
        self.stopped.send_replace(true);
    }

    /// A window that is behind holds up the browser, which then leaves pictures out.
    async fn tell(&self, window: Option<i64>, step: impl FnOnce(&mut Live) + Send + 'static) {
        let live = window.and_then(|window| self.routes().windows.get(&window).cloned());
        if let Some(live) = live {
            live.tell(step).await;
        }
    }

    async fn heard(&self, event: devtools::Event) -> Option<()> {
        let params = &event.params;
        let text = |name: &str| params[name].as_str().map(str::to_owned);
        match event.method.as_str() {
            "Target.attachedToTarget" => {
                let info = &params["targetInfo"];
                // The session of an agent is a second one of the whole browser.
                if info["type"] != "browser" {
                    let target = info["targetId"].as_str()?;
                    self.attached(target, params["sessionId"].as_str()?);
                    self.tell(self.window_of(target), Live::send_navigation)
                        .await;
                }
            }
            "Target.detachedFromTarget" => {
                let session = text("sessionId")?;
                let mut routes = self.routes();
                routes.pages.remove(&session);
                routes
                    .sessions
                    .retain(|_, known| known.as_ref() != Some(&session));
            }
            "Browser.downloadProgress" => {
                let (guid, state) = (text("guid")?, text("state")?);
                if state != "inProgress" {
                    let window = self.routes().downloads.remove(&guid);
                    let done = state == "completed";
                    self.tell(window, move |live| live.download_ended(guid, done))
                        .await;
                }
            }
            method => {
                let session = event.session.clone()?;
                let page = self.routes().pages.get(&session).cloned();
                if let Some(page) = page {
                    drop(page.send(event));
                    return None;
                }
                let window = {
                    let routes = self.routes();
                    let target = routes.target_of(&session)?;
                    routes.tab_of(target)?.window
                };
                if method == "Page.fileChooserOpened" {
                    let node = params["backendNodeId"].as_i64()?;
                    let several = params["mode"] == "selectMultiple";
                    self.tell(Some(window), move |live| {
                        live.open_chooser(session, node, several)
                    })
                    .await;
                } else if method == "Page.downloadWillBegin" {
                    let (guid, name) = (text("guid")?, text("suggestedFilename")?);
                    self.routes().downloads.insert(guid.clone(), window);
                    self.tell(Some(window), move |live| live.download_began(guid, name))
                        .await;
                }
            }
        }
        None
    }

    async fn report(self: &Arc<Self>, report: Report) {
        let said = match report {
            Report::Frame(frame) => {
                let step = move |live: &mut Live| {
                    if frame.still {
                        live.still(frame.picture);
                    } else {
                        live.frame(frame.picture);
                    }
                };
                return self.tell(Some(frame.window), step).await;
            }
            Report::Sound(sound, at) => {
                let step = move |live: &mut Live| live.hear(&sound.packet, at);
                return self.tell(Some(sound.window), step).await;
            }
            Report::Said(said) => said,
        };
        let of_tab = |tab| self.routes().window_of(tab);
        match said {
            FromEngine::Encodes { .. } => {}
            FromEngine::Tabs { tabs } => self.list(tabs).await,
            FromEngine::PageOpened { page, target } => {
                let named = self.routes().opening.remove(&page);
                drop(named.map(|named| named.send(target)));
            }
            FromEngine::Failed { window, problem } => {
                tracing::warn!(%problem, "the capture stopped");
                self.tell(Some(window), Live::capture_failed).await;
            }
            FromEngine::NoLayer { window, problem } => {
                tracing::warn!(%problem, "the browser's views take video");
                self.tell(Some(window), Live::take_video).await;
            }
            FromEngine::Layer {
                window,
                context,
                revision,
            } => {
                self.tell(Some(window), move |live| live.show_layer(context, revision))
                    .await;
            }
            FromEngine::Shape { tab, shape } => {
                self.tell(of_tab(tab), move |live| live.shape(shape)).await;
            }
            FromEngine::Menu {
                tab,
                frame,
                menu,
                items,
            } => {
                self.tell(of_tab(tab), move |live| {
                    live.open_list(tab, frame, menu, items)
                })
                .await;
            }
            FromEngine::Context {
                tab,
                selection,
                link,
            } => {
                self.tell(of_tab(tab), move |live| {
                    live.context_menu(tab, &selection, link)
                })
                .await;
            }
            FromEngine::Copied { tab, text } => {
                self.tell(of_tab(tab), move |live| live.copy(&text)).await;
            }
            FromEngine::Icon { tab, png } => {
                self.tell(of_tab(tab), move |live| live.icon(tab, png))
                    .await;
            }
        }
    }

    async fn list(self: &Arc<Self>, tabs: Vec<EngineTab>) {
        let mut windows = Vec::new();
        {
            let mut routes = self.routes();
            for target in tabs.iter().filter_map(|tab| tab.target.as_ref()) {
                if let Entry::Vacant(new) = routes.sessions.entry(target.clone()) {
                    new.insert(None);
                    let (engine, target) = (Arc::clone(self), target.clone());
                    tokio::spawn(async move { engine.attach(&target).await });
                }
            }
            for (window, live) in &routes.windows {
                let own = tabs.iter().filter(|tab| tab.window == *window);
                windows.push((live.clone(), own.cloned().collect::<Vec<_>>()));
            }
            routes.tabs = tabs;
        }
        for (live, tabs) in windows {
            live.tell(move |live| live.tabs(tabs)).await;
        }
        self.placed.send_replace(());
    }
}

fn arguments(profile: &Path, link: &Path, system_keychain: bool, privacy: &Privacy) -> Vec<String> {
    let mut arguments = vec![
        format!("--kodosi-profile={}", profile.display()),
        format!("--kodosi-link={}", link.display()),
        format!("--disable-features={}", features_off(privacy).join(",")),
        "--disable-blink-features=WebAuth".to_owned(),
    ];
    if !privacy.cross_site_cookies {
        arguments.push("--enable-features=ForceThirdPartyCookieBlockingEnabled".to_owned());
    }
    if !system_keychain {
        arguments.extend([
            "--use-mock-keychain".to_owned(),
            "--password-store=basic".to_owned(),
        ]);
    }
    arguments
}

fn features_off(privacy: &Privacy) -> Vec<&'static str> {
    // FedCm crashes Alloy-style CEF 158 via null BrowserWindowInterface (CEF #4373).
    let mut features = vec!["AimEnabled", "FedCm", "PreconnectToSearch"];
    if !privacy.form_predictions {
        features.push("AutofillServerCommunication");
    }
    features
}

fn ended(status: std::process::ExitStatus) -> String {
    if status.code() == Some(crate::link::AS_ROOT) {
        "it does not run as root, because Chromium's sandbox needs a normal user. Run Kodosi as a normal user.".to_owned()
    } else {
        format!("the program ended: {status}")
    }
}

/// The process ends with this, and before when this is notified.
struct Life(Arc<Notify>);

impl Life {
    fn of(mut process: Child) -> Self {
        let kill = Arc::<Notify>::default();
        let killed = Arc::clone(&kill);
        tokio::spawn(async move {
            tokio::select! {
                _ = process.wait() => {}
                () = killed.notified() => {}
            }
        });
        Self(kill)
    }
}

impl Drop for Life {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

pub fn engine_executable(engine: &Path) -> PathBuf {
    if cfg!(target_os = "macos")
        && engine
            .extension()
            .is_some_and(|extension| extension == "app")
    {
        engine.join(BUNDLE_PROGRAM)
    } else {
        engine.to_path_buf()
    }
}

fn launch(engine: &Path, arguments: &[String]) -> Result<Child, Error> {
    Command::new(engine_executable(engine))
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| Error::Engine(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_that_is_thrown_away_keeps_its_key_out_of_the_system_keychain() {
        for system_keychain in [true, false] {
            let options = arguments(
                Path::new("/p"),
                Path::new("/p/link.json"),
                system_keychain,
                &Privacy::default(),
            );
            for flag in ["--use-mock-keychain", "--password-store=basic"] {
                assert_eq!(options.iter().any(|arg| arg == flag), !system_keychain);
            }
        }
    }
}
