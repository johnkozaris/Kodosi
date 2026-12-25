//! The task of one canvas. It alone changes what the canvas shows: its files, its screen and its
//! browser.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    browser::{self, Browser, own_profile},
    browser_agent::{self, AgentBrowser},
    files::{self, Files, key_of},
    handle::{CanvasHandle, CanvasServices, SavedCanvas, Step, pictures},
};
use crate::shared_screen::ScreenState;
use crate::{
    canvas::{Canvas, CanvasAnswer, CanvasOpen, CanvasScreen},
    pipe::{BROWSER_PIPE, SCREEN_PIPE},
    shared_screen::ScreenShown,
    steps::Jobs,
    text::Text,
};

const CHECK: Duration = Duration::from_secs(1);

/// The mark of this computer's screen on the canvas.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScreenMark {
    Off,
    Shown,
    /// It was there before the session started again, and waits until the screen can be shown.
    ComesBack,
}

pub(super) struct Task {
    pub(super) id: Uuid,
    steps: mpsc::Receiver<Step>,
    pub(super) jobs: Jobs<Self>,
    /// Whether the canvas ends for good after this turn, and who waits for it.
    pub(super) ends: Option<(bool, oneshot::Sender<()>)>,
    published: watch::Sender<Canvas>,
    saved: watch::Sender<SavedCanvas>,
    pub(super) services: CanvasServices,
    pub(super) agent: Arc<AgentBrowser>,
    pub(super) folder: watch::Receiver<PathBuf>,
    pub(super) shared: watch::Receiver<bool>,
    desktop: crate::desktop::Session,
    desktop_revision: watch::Receiver<Option<u64>>,
    screen_state: watch::Receiver<ScreenState>,
    screen: ScreenMark,
    getting: watch::Receiver<Option<u8>>,
    pub(super) files: Files,
    pub(super) browser: Option<Browser>,
    /// The window that closes now. The next one has the same name and profile, so it waits.
    pub(super) leaving: Option<CancellationToken>,
    pub(super) open: Option<CanvasOpen>,
    pub(super) change: Option<CanvasOpen>,
    restored: Option<u64>,
    home: String,
}

impl Task {
    pub(super) fn new(
        handle: &CanvasHandle,
        pages: &Path,
        steps: mpsc::Receiver<Step>,
        published: watch::Sender<Canvas>,
        folder: watch::Receiver<PathBuf>,
    ) -> Self {
        let services = handle.services.clone();
        let desktop = handle.desktop.clone();
        let home = kodosi_os::fs::home_dir().ok();
        Self {
            id: handle.id,
            steps,
            jobs: Jobs::default(),
            ends: None,
            published,
            saved: handle.saved.clone(),
            agent: Arc::clone(&handle.agent),
            folder,
            shared: desktop.sharing(),
            desktop_revision: desktop.subscribe(),
            desktop,
            screen_state: services.screen.state(),
            screen: ScreenMark::Off,
            getting: services.browsers.getting(),
            services,
            files: Files::new(pages),
            browser: None,
            leaving: None,
            open: None,
            change: None,
            restored: None,
            home: home
                .and_then(|home| home.into_os_string().into_string().ok())
                .unwrap_or_default(),
        }
    }

    pub(super) async fn run(mut self) {
        let mut check = tokio::time::interval(CHECK);
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            if let Some((remove, ended)) = self.ends.take() {
                self.end(remove).await;
                let _ = ended.send(());
                return;
            }
            let opening = self.browser.as_ref().is_some_and(Browser::is_opening);
            tokio::select! {
                step = self.steps.recv() => match step {
                    Some(step) => step(&mut self).await,
                    None => {
                        self.desktop.close();
                        return self.end(false).await;
                    }
                },
                step = self.jobs.next() => step(&mut self),
                news = browser::news(&mut self.browser) => self.browser_news(news).await,
                Ok(()) = self.shared.changed() => self.keep_sign_ins_apart(),
                Ok(()) = self.getting.changed(), if opening => self.publish(),
                Ok(()) = self.desktop_revision.changed() => self.publish(),
                Ok(()) = self.screen_state.changed() => {
                    self.bring_back_screen();
                    self.publish();
                }
                _ = check.tick(), if !self.files.is_empty() => {
                    let checked = self.files.check().await;
                    if let Some(key) = checked.changed.into_iter().next() {
                        self.change = Some(self.mark(key));
                    }
                    if checked.any {
                        self.publish();
                    }
                }
            }
        }
    }

    pub(super) fn publish(&self) {
        let (paths, preferred) = self.files.saved();
        self.saved.send_replace(SavedCanvas {
            paths,
            preferred,
            browser: self
                .browser
                .as_ref()
                .and_then(|browser| browser.address.clone()),
            screen: self.screen != ScreenMark::Off,
        });
        let shows = |mark: &&CanvasOpen| match mark.key.as_str() {
            BROWSER_PIPE => self.browser.is_some(),
            SCREEN_PIPE => self.screen == ScreenMark::Shown,
            key => self.files.contains(key),
        };
        let canvas = Canvas {
            desktop_revision: *self.desktop_revision.borrow(),
            items: self.files.items(),
            browser: self
                .browser
                .as_ref()
                .map(|browser| browser.listed(*self.getting.borrow())),
            screen: (self.screen == ScreenMark::Shown).then(|| CanvasScreen {
                shared: self.services.screen.can_watch(),
            }),
            open: self.open.as_ref().filter(shows).cloned(),
            change: self.change.as_ref().filter(shows).cloned(),
            restored: self.restored,
            home: self.home.clone(),
        };
        self.published.send_if_modified(|current| {
            let news = *current != canvas;
            if news {
                *current = canvas;
            }
            news
        });
    }

    pub(super) fn mark(&self, key: String) -> CanvasOpen {
        let at = [&self.open, &self.change]
            .into_iter()
            .flatten()
            .map(|mark| mark.at + 1)
            .fold(crate::clock::now_ms(), u64::max);
        CanvasOpen { key, at }
    }

    pub(super) async fn show_screen(&mut self, screen: ScreenShown) -> Result<(), Text> {
        self.services.screen.show(screen).await?;
        self.screen = ScreenMark::Shown;
        Ok(())
    }

    pub(super) fn show_offered_screen(&mut self) -> CanvasAnswer {
        self.screen = ScreenMark::Shown;
        self.publish();
        CanvasAnswer::Done
    }

    fn bring_back_screen(&mut self) {
        if self.screen == ScreenMark::ComesBack && self.screen_state.borrow().is_available() {
            self.screen = ScreenMark::Shown;
        }
    }

    pub(super) async fn read(
        &mut self,
        key: String,
        revision: u64,
        offset: u64,
        preview: bool,
    ) -> Result<CanvasAnswer, Text> {
        let before = self.files.stamp.now();
        let answer = self.files.read(&key, revision, offset, preview).await;
        if matches!(&answer, Ok(CanvasAnswer::Stale { revision }) if *revision > before) {
            self.change = Some(self.mark(key));
            self.publish();
        }
        answer
    }

    /// Takes things off the canvas. No key means every file.
    pub(super) async fn remove(&mut self, keys: Vec<String>) -> Result<CanvasAnswer, Text> {
        let everything = keys.is_empty();
        let (parts, files): (Vec<_>, Vec<_>) = keys
            .into_iter()
            .partition(|key| key == BROWSER_PIPE || key == SCREEN_PIPE);
        for part in parts {
            if part == BROWSER_PIPE {
                self.take_off_browser();
            } else {
                self.screen = ScreenMark::Off;
            }
        }
        if everything || !files.is_empty() {
            self.files.remove(&files).await;
        }
        self.publish();
        Ok(CanvasAnswer::Done)
    }

    pub(super) async fn trash(&mut self, key: String) -> Result<CanvasAnswer, Text> {
        let (path, name) = self
            .files
            .file(&key)
            .ok_or_else(|| text!("This item is no longer on the canvas."))?;
        self.services.documents.close_for_removal(&path).await;
        let moved = tokio::task::spawn_blocking(move || kodosi_os::fs::move_to_trash(&path))
            .await
            .unwrap_or_else(|stopped| Err(std::io::Error::other(stopped)));
        if let Err(problem) = moved {
            tracing::warn!(%problem, "a file of the canvas did not go to the trash");
            return Err(text!(
                "{name} could not be moved to the trash, so it stays in its folder.",
                name = &name
            ));
        }
        self.files.remove(&[key]).await;
        self.publish();
        Ok(CanvasAnswer::Done)
    }

    pub(super) async fn show_attached(&mut self, path: PathBuf) -> Result<String, Text> {
        let key = key_of(&path);
        let files = files::examine_all(vec![path]).await?;
        self.files.show(files).await;
        self.publish();
        Ok(key)
    }

    pub(super) fn edited(&mut self, file: PathBuf) {
        let key = key_of(&kodosi_os::fs::canonicalize(&file).unwrap_or(file));
        if self.files.contains(&key) {
            self.change = Some(self.mark(key));
            self.publish();
        }
    }

    pub(super) async fn restore(&mut self, saved: SavedCanvas, from: Uuid) {
        self.files.restore(saved.paths, saved.preferred).await;
        if saved.screen {
            self.screen = ScreenMark::ComesBack;
            self.bring_back_screen();
        }
        let earlier = own_profile(&self.services.data_root, from);
        let profile = own_profile(&self.services.data_root, self.id);
        let moved = tokio::task::spawn_blocking(move || browser::move_profile(&earlier, &profile));
        drop(moved.await);
        if saved.browser.is_some() {
            self.browser().address = saved.browser;
        }
        self.restored = Some(self.files.stamp.now());
        self.publish();
    }

    async fn end(&mut self, remove: bool) {
        if remove {
            let pictures = pictures(&self.services.data_root, self.id);
            drop(tokio::fs::remove_dir_all(pictures).await);
        }
        if remove || self.browser.is_some() {
            self.end_browser(remove);
        }
        if let Some(leaving) = self.leaving.take() {
            leaving.cancelled().await;
        }
    }
}

pub(crate) fn keep_profiles(data_root: &Path, returning: &HashSet<Uuid>) {
    let mut left = browser::left_profiles(data_root, returning);
    left.extend(
        std::fs::read_dir(data_root.join("render"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path()),
    );
    if left.is_empty() {
        return;
    }
    drop(
        std::thread::Builder::new()
            .name("kodosi-profiles".into())
            .spawn(move || {
                for folder in left {
                    drop(std::fs::remove_dir_all(folder));
                }
            }),
    );
}

pub(crate) async fn close_left(data_root: &Path) {
    browser_agent::close_left(data_root).await;
}
