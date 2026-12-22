use std::collections::HashSet;

use serde_json::json;

use super::{Live, MOST_ADDRESS, MOST_LINE, capture::Feed, cut};
use crate::{
    engine::{ATTACH_LIMIT, Opening},
    link::{EngineTab, MOST_ICON, ToEngine},
    message::Tab,
};

const BLANK: &str = "about:blank";

pub(super) enum Selection {
    New(Option<Opening>),
    Tab { id: i64, sent: bool },
}

pub(super) enum Navigation {
    Open(String),
    Reload,
}

impl Live {
    fn retire_tab(&mut self) {
        self.sound = None;
        self.sent_sound = None;
        for seat in self.seats.values_mut() {
            seat.listener = None;
            seat.mailbox.silence();
        }
        self.interrupt_input();
        self.dirty |= !self.state.pointers.is_empty();
        self.state.pointers.clear();
        self.moved.clear();
        if self.active.is_some()
            && let Some(control) = &mut self.control
            && control.selection.is_none()
        {
            control.navigation = None;
        }
        self.stop_video();
        self.capturing.retire();
        self.layering.retire();
        self.dismiss_chooser();
    }

    pub(super) fn tabs(&mut self, tabs: Vec<EngineTab>, active: Option<i64>) -> bool {
        if self.active == active && self.reported == tabs {
            self.send_navigation();
            if self.capturing == Feed::Retired || self.layering == Feed::Retired {
                self.update_capture();
            }
            return false;
        }
        let emptied = !self.state.tabs.is_empty() && tabs.is_empty();
        let before = self.reported.iter().find(|tab| Some(tab.id) == self.active);
        let after = tabs.iter().find(|tab| Some(tab.id) == active);
        let selection = after.and_then(|tab| tab.selection);
        let switched = self.active != active || self.state.selection != selection;
        let changed_address = before.map(|tab| &tab.address) != after.map(|tab| &tab.address);
        // Chromium stops only the page that asks. Its question waits until someone looks at that page.
        let dialog = after.and_then(|tab| tab.dialog.as_ref());
        let foreground = dialog != self.state.dialog.as_ref()
            || switched
            || changed_address
            || before
                .zip(after)
                .is_some_and(|(old, new)| old.title != new.title || old.loading != new.loading);
        if switched {
            self.retire_tab();
        } else if changed_address {
            self.close_menu(None);
            self.flow.invalidate_picture();
            self.dismiss_chooser();
        }
        self.active = active;
        self.state.selection = selection;
        if dialog.is_some() && self.state.dialog.is_none() {
            self.interrupt_input();
        }
        self.state.dialog = dialog.cloned();
        self.state.tabs = tabs
            .iter()
            .map(|tab| Tab {
                id: tab.id.to_string(),
                title: cut(&tab.title, MOST_LINE),
                address: cut(&tab.address, MOST_ADDRESS),
                active: Some(tab.id) == self.active,
                loading: tab.loading,
                blocked: tab.blocked,
            })
            .collect();
        self.reported = tabs;
        self.sync_adblock();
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
        emptied
    }

    pub(super) fn sync_adblock(&mut self) -> bool {
        let address = self
            .active
            .and_then(|id| self.reported.iter().find(|tab| tab.id == id))
            .map(|tab| tab.address.as_str());
        let next = self.adblock.borrow_and_update().state_for(address);
        if self.state.adblock == next {
            false
        } else {
            self.state.adblock = next;
            true
        }
    }

    pub(super) fn icon(&mut self, tab: i64, png: String) {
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
        let tab = self.active?;
        let target = self
            .reported
            .iter()
            .find(|known| known.id == tab)?
            .target
            .as_ref()?;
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

    pub(super) fn send_navigation(&mut self) {
        let Some(control) = &mut self.control else {
            return;
        };
        if control.selection.is_none() && control.navigation.is_none() {
            return;
        }
        if tokio::time::Instant::now() >= control.deadline {
            self.cancel_navigation();
            return;
        }
        match &mut control.selection {
            Some(Selection::Tab { id, sent }) => {
                if !self.reported.iter().any(|known| known.id == *id) {
                    self.cancel_navigation();
                    return;
                }
                if !*sent {
                    *sent = self.engine.try_command(ToEngine::Activate { tab: *id });
                }
                if !*sent || self.active != Some(*id) {
                    return;
                }
            }
            Some(Selection::New(opening)) => {
                let Some(request) = opening else {
                    *opening = self.engine.open_tab(self.id, BLANK);
                    return;
                };
                let Some(tab) = request.tab(&self.reported) else {
                    return;
                };
                if self.active != Some(tab) {
                    self.cancel_navigation();
                    return;
                }
            }
            None => {}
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
        if self
            .engine
            .devtools()
            .try_send(method, &params, Some(&session))
        {
            self.may_download = true;
            self.cancel_navigation();
        }
    }

    pub(super) fn switching(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(|control| control.selection.is_some())
    }

    pub(super) fn known_tab(&self, id: &str) -> Option<i64> {
        let tab = id.parse().ok()?;
        self.reported
            .iter()
            .any(|seen| seen.id == tab)
            .then_some(tab)
    }

    pub(super) fn set_adblock(&mut self, site: bool, enabled: bool) {
        let active_tab = self
            .active
            .and_then(|id| self.reported.iter().find(|tab| tab.id == id));
        let host = if site {
            let Some(host) = active_tab.and_then(|tab| crate::adblock::page_host(&tab.address))
            else {
                return;
            };
            Some(host)
        } else {
            None
        };
        let Some(config) = self.adblock_control.change(host.as_deref(), enabled) else {
            return;
        };
        self.engine.command(ToEngine::Adblock {
            enabled: config.enabled,
            excluded: config.excluded,
        });
        if let Some(tab) = active_tab.filter(|tab| !tab.address.is_empty() && tab.address != BLANK)
        {
            self.engine.command(ToEngine::Reload { tab: tab.id });
        }
        if self.sync_adblock() {
            self.publish();
        }
    }

    pub(super) fn move_in_history(&mut self, step: i64) {
        let Some(session) = self.active_session() else {
            return;
        };
        self.may_download = true;
        let devtools = self.engine.devtools().clone();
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
