use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use serde_json::json;
use stream::pipe::Steps;
use tokio::sync::watch;

use super::{
    Live, MOST_ADDRESS, MOST_LINE, MOST_TEXT,
    control::{Actor, Copied},
    cut,
};
use crate::{
    engine::ATTACH_LIMIT,
    link::ToEngine,
    message::{Chooser, Menu, MenuContext, MenuItem, State},
};

const MOST_ITEMS: usize = 1000;
static MENUS: AtomicU32 = AtomicU32::new(1);
const COPY_SELECTION: u32 = 0;
const COPY_LINK: u32 = 1;

/// CDP can see a prompt before the window receives the engine's tab report.
/// Both answer paths use that report's ID and wait for the same prompt to retire.
#[derive(Clone)]
pub(crate) struct Dialogs {
    live: Steps<Live>,
    state: watch::Receiver<State>,
}

impl Dialogs {
    pub(super) fn new(live: &Steps<Live>, state: &watch::Receiver<State>) -> Self {
        Self {
            live: live.clone(),
            state: state.clone(),
        }
    }

    /// Whether the window reports the prompts of this tab. It reports only those of the tab in front.
    pub(crate) fn shows(&self, tab: i64) -> bool {
        in_front(&self.state.borrow(), &tab.to_string())
    }

    pub(crate) async fn answer_tab(
        &mut self,
        tab: i64,
        accept: bool,
        text: Option<String>,
    ) -> bool {
        let tab = tab.to_string();
        let shown = |s: &State| in_front(s, &tab);
        let id = {
            let ready = self.state.wait_for(|s| !shown(s) || s.dialog.is_some());
            let Ok(Ok(state)) = tokio::time::timeout(ATTACH_LIMIT, ready).await else {
                return false;
            };
            let Some(dialog) = state.dialog.as_ref().filter(|_| shown(&state)) else {
                return false;
            };
            dialog.id.clone()
        };
        self.answer(id, accept, text).await
    }

    pub(super) async fn answer(&mut self, id: String, accept: bool, text: Option<String>) -> bool {
        let asked = id.clone();
        let answered = self
            .live
            .ask(move |live| live.answer_dialog(asked, accept, text));
        if answered.await != Some(true) {
            return false;
        }
        let retired = self
            .state
            .wait_for(|s| s.dialog.as_ref().is_none_or(|d| d.id != id));
        matches!(tokio::time::timeout(ATTACH_LIMIT, retired).await, Ok(Ok(_)))
    }
}

fn in_front(state: &State, tab: &str) -> bool {
    state.tabs.iter().any(|t| t.active && t.id == tab)
}

pub(super) enum OpenMenu {
    List {
        tab: i64,
        frame: i64,
        menu: u32,
    },
    Context {
        selection: String,
        link: Option<String>,
    },
}

pub(super) struct Waiting {
    pub(super) seat: u64,
    pub(super) person: String,
    pub(super) chooser: Chooser,
    session: String,
    node: i64,
    files: HashMap<String, PathBuf>,
}

fn file_key() -> Option<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).ok()?;
    Some(format!("{:032x}", u128::from_ne_bytes(random)))
}

impl Waiting {
    fn offer(&mut self, path: PathBuf) -> Option<String> {
        if self.files.len() >= MOST_ITEMS || path.to_str().is_none() {
            return None;
        }
        let key = file_key()?;
        self.files.insert(key.clone(), path);
        Some(key)
    }

    pub(super) fn selected(&self, keys: &[String]) -> Option<Vec<&Path>> {
        if keys.len() > self.files.len() || (!self.chooser.several && keys.len() > 1) {
            return None;
        }
        let mut seen = HashSet::new();
        keys.iter()
            .map(|key| {
                if !seen.insert(key) {
                    return None;
                }
                self.files.get(key).map(PathBuf::as_path)
            })
            .collect()
    }
}

impl Live {
    pub(super) fn answer_dialog(&mut self, id: String, accept: bool, text: Option<String>) -> bool {
        if self
            .state
            .dialog
            .as_ref()
            .is_none_or(|dialog| dialog.id != id)
        {
            return false;
        }
        let Some(tab) = self.front().map(|tab| tab.id) else {
            return false;
        };
        self.engine.command(ToEngine::Dialog {
            tab,
            id: Some(id),
            accept,
            text,
        });
        if accept {
            self.downloads.allow();
        }
        true
    }

    /// The one who gets a menu of this tab, if people see and use the tab.
    fn asks(&self, tab: i64) -> Option<String> {
        let front = self.front().is_some_and(|front| front.id == tab);
        let control = self.control.as_ref()?;
        (front && !self.switching() && self.state.dialog.is_none()).then(|| control.viewer.clone())
    }

    pub(crate) fn open_list(&mut self, tab: i64, frame: i64, menu: u32, items: Vec<MenuItem>) {
        let Some(viewer) = self.asks(tab) else {
            return;
        };
        self.open_menu = Some(OpenMenu::List { tab, frame, menu });
        let items = items
            .into_iter()
            .take(MOST_ITEMS)
            .map(|item| MenuItem {
                label: cut(&item.label, MOST_LINE),
                ..item
            })
            .collect();
        self.state.menu = Some(self.menu_of(viewer, items, None));
        self.dirty = true;
    }

    pub(crate) fn context_menu(&mut self, tab: i64, selection: &str, link: Option<String>) {
        let Some(viewer) = self.asks(tab) else {
            return;
        };
        let context = MenuContext {
            selection: cut(selection, MOST_LINE),
            link: link.as_deref().map(|link| cut(link, MOST_ADDRESS)),
        };
        self.open_menu = Some(OpenMenu::Context {
            selection: cut(selection, MOST_TEXT),
            link,
        });
        self.state.menu = Some(self.menu_of(viewer, Vec::new(), Some(context)));
        self.dirty = true;
    }

    fn menu_of(&self, viewer: String, items: Vec<MenuItem>, context: Option<MenuContext>) -> Menu {
        let (x, y) = self
            .state
            .pointers
            .iter()
            .find(|p| p.viewer == viewer)
            .map(|p| (p.x, p.y))
            .unwrap_or_else(|| {
                (
                    f64::from(self.state.width) / 2.0,
                    f64::from(self.state.height) / 2.0,
                )
            });
        Menu {
            // Viewer actions belong to this opening, even if the engine reuses its menu ID.
            id: MENUS.fetch_add(1, Ordering::Relaxed),
            viewer,
            x,
            y,
            items,
            context,
        }
    }

    pub(super) fn close_menu(&mut self, choice: Option<u32>) {
        let Some(shown) = self.state.menu.take() else {
            return;
        };
        self.dirty = true;
        match self.open_menu.take() {
            Some(OpenMenu::Context { selection, link }) => {
                let copy = match choice {
                    Some(COPY_SELECTION) => Some(selection).filter(|words| !words.is_empty()),
                    Some(COPY_LINK) => link,
                    _ => None,
                };
                if let Some(text) = copy {
                    self.copied = Some(Copied {
                        viewer: shown.viewer,
                        text,
                    });
                }
            }
            Some(OpenMenu::List { tab, frame, menu }) => {
                if choice.is_some() {
                    self.downloads.allow();
                }
                self.engine.command(ToEngine::Pick {
                    tab,
                    frame,
                    menu,
                    choice,
                });
            }
            None => {}
        }
    }

    pub(super) fn dismiss_chooser(&mut self) {
        if self.chooser.take().is_some() {
            self.dirty = true;
        }
    }

    pub(super) fn offer(&mut self, path: PathBuf) -> Option<String> {
        self.chooser.as_mut()?.offer(path)
    }

    pub(crate) fn open_chooser(&mut self, session: String, node: i64, several: bool) {
        if self.actor == Actor::Agent || self.active_session().as_ref() != Some(&session) {
            return;
        }
        self.dismiss_chooser();
        let Some(control) = &self.control else { return };
        let Some(seat) = self.seats.get(&control.viewer) else {
            return;
        };
        let Some(id) = file_key() else { return };
        self.chooser = Some(Waiting {
            seat: seat.place.number,
            person: seat.place.viewer.person.clone(),
            chooser: Chooser { id, several },
            session,
            node,
            files: HashMap::new(),
        });
        self.dirty = true;
    }

    pub(super) fn give_files(&mut self, viewer: &str, chooser: &str, keys: &[String]) {
        let Some(waiting) = &self.chooser else { return };
        let Some(seat) = self.seats.get(viewer) else {
            return;
        };
        if !self.in_control(viewer)
            || waiting.seat != seat.place.number
            || chooser != waiting.chooser.id
        {
            return;
        }
        if self.active_session().as_ref() != Some(&waiting.session) {
            self.dismiss_chooser();
            return;
        }
        let Some(files) = waiting.selected(keys) else {
            return;
        };
        if !files.is_empty() {
            self.engine.devtools.send(
                "DOM.setFileInputFiles",
                &json!({ "files": files, "backendNodeId": waiting.node }),
                Some(&waiting.session),
            );
        }
        self.chooser = None;
        self.dirty = true;
    }
}
