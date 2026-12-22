mod helper;

use std::{
    path::Path,
    sync::{Arc, Weak},
};

use ::screen::{Screens, Wanted};
use serde::{Deserialize, Serialize};
use shared_browser::Viewer;
use tokio::sync::watch;

use super::{PipeEnds, ScreenAccess, ScreenShown, pipe};
use crate::{runtime::saver::Saver, text::Text};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Setting {
    allowed: bool,
}

/// Which screen this computer has, and whether the person at it shares it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScreenState {
    allowed: bool,
    screen: Option<Sharing>,
}

impl ScreenState {
    pub(crate) const fn is_available(self) -> bool {
        self.screen.is_some()
    }

    /// Nobody sits at a virtual screen, so nobody has to share it.
    fn is_watchable(self) -> bool {
        self.allowed || self.screen == Some(Sharing::Virtual)
    }
}

#[derive(Clone)]
pub(crate) struct ScreenHost(Arc<Shared>);

struct Shared {
    state: watch::Sender<ScreenState>,
    saver: Saver,
    screens: Option<Screens>,
}

impl ScreenHost {
    pub(crate) fn new(data_root: &Path, owner: watch::Receiver<Option<String>>) -> Self {
        let (setting, saver) = Saver::load::<Setting>(
            data_root.join("screen.json"),
            "whether the screen is shared",
        );
        let host = Self(Arc::new_cyclic(|host: &Weak<Shared>| {
            let host = Weak::clone(host);
            let screens = helper::screens(data_root, owner, move || {
                if let Some(host) = host.upgrade() {
                    host.stop();
                }
            });
            let state = ScreenState {
                allowed: setting.allowed && screens.is_some(),
                screen: None,
            };
            Shared {
                state: watch::channel(state).0,
                saver,
                screens,
            }
        }));
        if host.0.screens.is_some() {
            tokio::spawn(watch_desktop(Arc::downgrade(&host.0)));
        }
        host
    }

    async fn look(&self) -> Option<Sharing> {
        let screen = if self.0.screens.is_some() {
            desktop_shares().await
        } else {
            None
        };
        self.0.found(screen);
        screen
    }

    pub(crate) fn state(&self) -> watch::Receiver<ScreenState> {
        self.0.state.subscribe()
    }

    pub(crate) fn is_allowed(&self) -> bool {
        self.0.state.borrow().allowed
    }

    pub(crate) fn can_watch(&self) -> bool {
        self.0.state.borrow().is_watchable()
    }

    pub(crate) async fn shares_a_display(&self) -> bool {
        self.look().await == Some(Sharing::Display)
    }

    pub(crate) async fn turn_on(&self) -> Result<(), Text> {
        if !self.shares_a_display().await {
            return Err(cannot_share());
        }
        let Some(screens) = self.0.screens.clone() else {
            return Ok(());
        };
        self.0.set(true);
        if let Err(problem) = screens.ask().await {
            tracing::warn!(%problem, "Kodosi Screen could not ask for its permissions");
        }
        Ok(())
    }

    pub(crate) fn turn_off(&self) {
        self.0.set(false);
        self.0.end();
    }

    pub(crate) async fn access(&self) -> Option<ScreenAccess> {
        if !self.shares_a_display().await {
            return None;
        }
        let access = self.screens().await.ok()?.access().await.ok()?;
        Some(ScreenAccess {
            screen: access.screen,
            input: access.input,
        })
    }

    pub(crate) fn keeps_a_desktop(&self) -> bool {
        self.0
            .screens
            .as_ref()
            .is_some_and(Screens::keeps_a_desktop)
    }

    pub(crate) async fn offered(&self) -> Result<(), Text> {
        self.look().await.map(drop).ok_or_else(cannot_share)
    }

    pub(crate) async fn watch(&self, viewer: Viewer) -> Result<PipeEnds, Text> {
        let watching = self.screens().await?.watch(viewer).await;
        watching.map(pipe::carry).map_err(|problem| match problem {
            ::screen::Error::Occupied => text!(
                "Kodosi is controlling one window on this computer. The whole screen comes back when control ends."
            ),
            problem => Text::plain(problem.to_string()),
        })
    }

    pub(crate) async fn windows(&self) -> Option<::screen::Listing> {
        self.0.screens.as_ref()?.windows().await.ok()
    }

    pub(crate) async fn show(&self, shown: ScreenShown) -> Result<(), Text> {
        let wanted = match shown {
            ScreenShown::Screen => Wanted::Screen,
            ScreenShown::Window { words } => Wanted::Window(words),
        };
        self.screens().await?.show(wanted).await;
        Ok(())
    }

    pub(crate) async fn close(&self) {
        if let Some(screens) = &self.0.screens {
            screens.stop().await;
        }
        self.0.saver.saved().await;
    }

    async fn screens(&self) -> Result<Screens, Text> {
        self.offered().await?;
        self.can_watch().ok_or_else(off)?;
        self.0.screens.clone().ok_or_else(off)
    }
}

impl Shared {
    fn found(&self, screen: Option<Sharing>) {
        self.state
            .send_if_modified(|state| std::mem::replace(&mut state.screen, screen) != screen);
    }

    fn set(&self, allowed: bool) -> bool {
        let changed = self
            .state
            .send_if_modified(|state| std::mem::replace(&mut state.allowed, allowed) != allowed);
        if changed {
            self.saver.save_json(&Setting { allowed });
        }
        changed
    }

    fn stop(&self) {
        if self.set(false) {
            self.end();
        }
    }

    fn end(&self) {
        if let Some(screens) = self.screens.clone() {
            tokio::spawn(async move { screens.stop().await });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sharing {
    Display,
    Virtual,
}

#[cfg(target_os = "linux")]
async fn desktop_shares() -> Option<Sharing> {
    use std::sync::atomic::{AtomicBool, Ordering};

    static PORTAL_SHARES: AtomicBool = AtomicBool::new(false);
    let desktop = match tokio::task::spawn_blocking(::screen::Screen::find)
        .await
        .ok()
        .flatten()?
    {
        ::screen::Screen::Virtual(_) => return Some(Sharing::Virtual),
        ::screen::Screen::Display(desktop) => desktop,
    };
    if desktop.on_x11() || PORTAL_SHARES.load(Ordering::Relaxed) {
        return Some(Sharing::Display);
    }
    let shares = tokio::task::spawn_blocking(kodosi_os::screen::portal_shares)
        .await
        .unwrap_or(false);
    PORTAL_SHARES.store(shares, Ordering::Relaxed);
    shares.then_some(Sharing::Display)
}

#[cfg(not(target_os = "linux"))]
fn desktop_shares() -> std::future::Ready<Option<Sharing>> {
    std::future::ready(Some(Sharing::Display))
}

#[cfg(target_os = "linux")]
const DESKTOP_CHECK: std::time::Duration = std::time::Duration::from_mins(1);

#[cfg(target_os = "linux")]
async fn watch_desktop(host: Weak<Shared>) {
    while let Some(shared) = host.upgrade() {
        ScreenHost(shared).look().await;
        tokio::time::sleep(DESKTOP_CHECK).await;
    }
}

#[cfg(not(target_os = "linux"))]
async fn watch_desktop(host: Weak<Shared>) {
    if let Some(shared) = host.upgrade() {
        ScreenHost(shared).look().await;
    }
}

fn cannot_share() -> Text {
    text!("This computer cannot share its screen.")
}

fn off() -> Text {
    text!(
        "Screen sharing is off on this computer. The person at it can turn it on in Kodosi's settings there."
    )
}

#[cfg(test)]
mod tests {
    use tokio::sync::watch;

    use super::{ScreenState, Shared, Sharing};
    use crate::runtime::saver::Saver;

    #[tokio::test]
    async fn devices_watch_a_virtual_screen_at_once_and_a_display_only_once_it_is_shared() {
        let folder = tempfile::tempdir().unwrap();
        let shared = Shared {
            state: watch::channel(ScreenState::default()).0,
            saver: Saver::file(
                folder.path().join("screen.json"),
                "whether the screen is shared",
            ),
            screens: None,
        };
        let state = shared.state.subscribe();
        shared.found(Some(Sharing::Display));
        assert!(state.borrow().is_available() && !state.borrow().is_watchable());
        shared.found(Some(Sharing::Virtual));
        assert!(
            state.borrow().is_watchable(),
            "nobody sits at a virtual screen to share it"
        );
        shared.found(Some(Sharing::Display));
        assert!(
            !state.borrow().is_watchable(),
            "the display that the account got since needs the person at the computer"
        );
        shared.set(true);
        assert!(state.borrow().is_watchable());
    }
}
