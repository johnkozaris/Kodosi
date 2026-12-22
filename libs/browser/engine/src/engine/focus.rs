//! Which tab of a window is in front, and what Chromium does for it.

use cef::*;

use super::{BACKGROUND_FRAME_RATE, SEEN_FRAME_RATE, commands::draw_rate, later, with};

const STARTUP_MS: i64 = 750;

#[derive(Default)]
pub(super) struct Focus {
    pub(super) active: Option<i64>,
    revision: u64,
}

impl Focus {
    pub(super) fn request(&mut self) -> u64 {
        self.revision = self.revision.wrapping_add(1);
        self.revision
    }

    pub(super) fn select(&mut self, tab: i64) -> TabChange {
        self.request();
        if self.active == Some(tab) {
            return TabChange::default();
        }
        self.switch_to(tab)
    }

    pub(super) fn created(&mut self, tab: i64, requested: Option<u64>) -> TabChange {
        if self.active.is_none() || requested == Some(self.revision) {
            self.switch_to(tab)
        } else {
            TabChange {
                hide: Some(tab),
                show: None,
            }
        }
    }

    fn switch_to(&mut self, tab: i64) -> TabChange {
        TabChange {
            hide: self.active.replace(tab),
            show: Some(tab),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct TabChange {
    pub(super) hide: Option<i64>,
    pub(super) show: Option<i64>,
}

impl TabChange {
    pub(super) fn apply(self) {
        if let Some(tab) = self.hide
            && let Some(host) = tab_host(tab)
        {
            host.set_focus(0);
            host.was_hidden(1);
            host.set_windowless_frame_rate(BACKGROUND_FRAME_RATE);
        }
        if let Some(tab) = self.show {
            show_tab(tab);
        }
    }
}

pub(super) fn show_tab(tab: i64) {
    if let Some(host) = tab_host(tab) {
        host.set_windowless_frame_rate(SEEN_FRAME_RATE);
        host.was_hidden(0);
        host.set_focus(1);
        if let Some(window) = with(|engine| {
            let window = engine.tabs.get(&tab)?.window;
            (!engine.shared_of(window)?.seen()).then_some(window)
        })
        .flatten()
        {
            let slowed = later(STARTUP_MS, move || {
                let front = with(|engine| engine.windows.get(&window)?.focus.active);
                if front.flatten() == Some(tab) {
                    draw_rate(window);
                }
            });
            if !slowed {
                draw_rate(window);
            }
        }
    }
}

fn tab_host(tab: i64) -> Option<BrowserHost> {
    with(|engine| engine.browser_of(tab)).flatten()?.host()
}

#[cfg(test)]
mod tests {
    use super::{Focus, TabChange};

    #[test]
    fn late_tabs_and_background_popups_cannot_take_focus_from_a_newer_choice() {
        let mut focus = Focus::default();
        let hide = |id| TabChange {
            hide: Some(id),
            show: None,
        };
        assert_eq!(
            focus.created(1, None),
            TabChange {
                hide: None,
                show: Some(1)
            }
        );
        let early = focus.request();
        let latest = focus.request();
        assert_eq!(focus.created(2, None), hide(2));
        assert_eq!(focus.created(3, Some(early)), hide(3));
        assert_eq!(focus.active, Some(1));
        assert_eq!(
            focus.created(4, Some(latest)),
            TabChange {
                hide: Some(1),
                show: Some(4)
            }
        );
        assert_eq!(focus.active, Some(4));
        let late = focus.request();
        assert_eq!(
            focus.select(1),
            TabChange {
                hide: Some(4),
                show: Some(1)
            }
        );
        assert_eq!(focus.created(5, Some(late)), hide(5));
        assert_eq!(focus.active, Some(1));
        let pending = focus.request();
        assert_eq!(focus.select(1), TabChange::default());
        assert_eq!(focus.created(6, Some(pending)), hide(6));
        assert_eq!(focus.active, Some(1));
    }
}
