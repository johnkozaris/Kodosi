use std::collections::HashSet;

use serde_json::json;

use super::{Live, MOST_ADDRESS, MOST_LINE, WindowEnd, cut};
use crate::{
    engine::ATTACH_LIMIT,
    link::{EngineTab, MOST_ICON, ToEngine},
    message::Tab,
};

pub(super) const BLANK: &str = "about:blank";

/// The tab that someone chose, until it is in front.
#[derive(Clone, Copy)]
pub(super) enum Selection {
    /// The one that carries this number once it is there.
    New(i64),
    Tab(i64),
}

pub(super) enum Navigation {
    Open(String),
    Reload,
}

impl Live {
    /// The page in front is another one, so nothing that belongs to the old one goes on.
    fn retire_tab(&mut self, had_front: bool) {
        self.sound = None;
        for seat in self.seats.values_mut() {
            seat.listener = None;
            seat.place.mailbox.silence();
        }
        self.interrupt_input();
        self.dirty |= !self.state.pointers.is_empty();
        self.state.pointers.clear();
        self.moved.clear();
        if had_front
            && let Some(control) = &mut self.control
            && control.selection.is_none()
        {
            control.navigation = None;
        }
        self.stop_video();
        self.dismiss_chooser();
    }

    pub(crate) fn tabs(&mut self, tabs: Vec<EngineTab>) {
        if self.tabs == tabs {
            self.send_navigation();
            return;
        }
        if tabs.is_empty() && !self.tabs.is_empty() {
            self.over = Some(WindowEnd::LastTab);
        }
        let before = self.front().cloned();
        self.tabs = tabs;
        let after = self.front().cloned();
        let of = |tab: &Option<EngineTab>| tab.as_ref().map(|tab| (tab.id, tab.selection));
        let switched = of(&before) != of(&after);
        let moved =
            before.as_ref().map(|tab| &tab.address) != after.as_ref().map(|tab| &tab.address);
        // Chromium stops only the page that asks. Its question waits until someone looks at that page.
        let dialog = after.as_ref().and_then(|tab| tab.dialog.clone());
        let foreground = dialog != self.state.dialog
            || switched
            || moved
            || before
                .as_ref()
                .zip(after.as_ref())
                .is_some_and(|(old, new)| (&old.title, old.loading) != (&new.title, new.loading));
        if switched {
            self.retire_tab(before.is_some());
        } else if moved {
            self.close_menu(None);
            self.flow.outdate();
            self.dismiss_chooser();
        }
        if dialog.is_some() && self.state.dialog.is_none() {
            self.interrupt_input();
        }
        self.state.dialog = dialog;
        self.state.selection = after.and_then(|tab| tab.selection);
        self.state.tabs = self
            .tabs
            .iter()
            .map(|tab| Tab {
                id: tab.id.to_string(),
                title: cut(&tab.title, MOST_LINE),
                address: cut(&tab.address, MOST_ADDRESS),
                active: tab.selection.is_some(),
                loading: tab.loading,
                blocked: tab.blocked,
            })
            .collect();
        self.show_blocker();
        let open: HashSet<&str> = self.state.tabs.iter().map(|tab| tab.id.as_str()).collect();
        self.icons.retain(|tab, _| open.contains(tab.as_str()));
        self.new_icons.retain(|tab, _| open.contains(tab.as_str()));
        self.send_navigation();
        self.update_capture();
        if foreground {
            self.publish();
        } else {
            self.dirty = true;
        }
    }

    /// Someone chose otherwise what is blocked, here or elsewhere.
    pub(super) fn block(&mut self) {
        let command = self.privacy.borrow_and_update().command();
        self.engine.command(command);
        if self.show_blocker() {
            self.publish();
        }
    }

    fn show_blocker(&mut self) -> bool {
        let address = self.front().map(|tab| tab.address.as_str());
        let next = self.privacy.borrow().state_for(address);
        std::mem::replace(&mut self.state.adblock, next) != next
    }

    pub(crate) fn icon(&mut self, tab: i64, png: String) {
        let tab = tab.to_string();
        let png = if png.len() <= MOST_ICON {
            png
        } else {
            String::new()
        };
        if self
            .icons
            .get(&tab)
            .map_or(png.is_empty(), |icon| *icon == png)
        {
            return;
        }
        if png.is_empty() {
            self.icons.remove(&tab);
        } else {
            self.icons.insert(tab.clone(), png.clone());
        }
        self.new_icons.insert(tab, png);
        self.dirty = true;
    }

    pub(super) fn select(&mut self, selection: Selection) {
        self.interrupt_input();
        self.dismiss_chooser();
        if let Some(control) = &mut self.control {
            control.navigation = None;
            control.selection = Some(selection);
            control.deadline = tokio::time::Instant::now() + ATTACH_LIMIT;
            self.send_navigation();
        }
    }

    pub(super) fn active_session(&self) -> Option<String> {
        let target = self.front()?.target.as_ref()?;
        self.engine.session_of(target)
    }

    pub(super) fn navigate(&mut self, navigation: Navigation) {
        self.interrupt_input();
        let Some(control) = &mut self.control else {
            return;
        };
        if control.navigation.is_none() || matches!(navigation, Navigation::Open(_)) {
            control.navigation = Some(navigation);
            if control.selection.is_none() {
                control.deadline = tokio::time::Instant::now() + ATTACH_LIMIT;
            }
        }
        self.send_navigation();
    }

    pub(super) fn cancel_navigation(&mut self) {
        if let Some(control) = &mut self.control {
            control.selection = None;
            control.navigation = None;
        }
    }

    /// Goes on with what the one in control chose, once the tab for it is in front and its page
    /// can be used.
    pub(crate) fn send_navigation(&mut self) {
        let front = self.front().map(|tab| tab.id);
        let Some(control) = &mut self.control else {
            return;
        };
        if control.selection.is_none() && control.navigation.is_none() {
            return;
        }
        let chosen = control.selection.map(|selection| {
            let is = |tab: &&EngineTab| match selection {
                Selection::Tab(id) => tab.id == id,
                Selection::New(ask) => tab.ask == Some(ask),
            };
            (selection, self.tabs.iter().find(is).map(|tab| tab.id))
        });
        let lost = match chosen {
            Some((Selection::Tab(_), None)) => true,
            Some((Selection::New(_), tab @ Some(_))) => tab != front,
            _ => false,
        };
        if lost || tokio::time::Instant::now() >= control.deadline {
            self.cancel_navigation();
            return;
        }
        if chosen.is_some_and(|(_, tab)| tab.is_none() || tab != front) {
            return;
        }
        control.selection = None;
        let Some(navigation) = &control.navigation else {
            return;
        };
        let (method, params) = match navigation {
            Navigation::Open(address) => ("Page.navigate", json!({ "url": address })),
            Navigation::Reload => ("Page.reload", json!({})),
        };
        let Some(session) = self.active_session() else {
            return;
        };
        self.engine.devtools.send(method, &params, Some(&session));
        self.may_download = true;
        self.cancel_navigation();
    }

    pub(super) fn switching(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(|control| control.selection.is_some())
    }

    pub(super) fn known_tab(&self, id: &str) -> Option<i64> {
        let tab = id.parse().ok()?;
        self.tabs.iter().any(|seen| seen.id == tab).then_some(tab)
    }

    pub(super) fn set_adblock(&mut self, site: bool, enabled: bool) {
        let front = self.front().map(|tab| (tab.id, tab.address.clone()));
        let address = front.as_ref().map(|(_, address)| address.as_str());
        let host = address.and_then(crate::adblock::page_host);
        if site && host.is_none()
            || !self
                .blocker
                .change(host.as_deref().filter(|_| site), enabled)
        {
            return;
        }
        self.block();
        if let Some((tab, _)) = front.filter(|(_, address)| !address.is_empty() && address != BLANK)
        {
            self.engine.command(ToEngine::Reload { tab });
        }
    }

    pub(super) fn move_in_history(&mut self, step: i64) {
        let Some(session) = self.active_session() else {
            return;
        };
        self.may_download = true;
        let devtools = self.engine.devtools.clone();
        tokio::spawn(async move {
            let Ok(history) = devtools
                .call("Page.getNavigationHistory", json!({}), Some(&session))
                .await
            else {
                return;
            };
            let entry = history["currentIndex"]
                .as_i64()
                .and_then(|index| usize::try_from(index + step).ok())
                .and_then(|index| history["entries"].get(index))
                .and_then(|entry| entry["id"].as_i64());
            if let Some(entry) = entry {
                devtools.send(
                    "Page.navigateToHistoryEntry",
                    &json!({ "entryId": entry }),
                    Some(&session),
                );
            }
        });
    }
}
