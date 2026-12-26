//! The order that a person gave to the sessions of a folder and to the folders of a computer.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::groups::{device_of, folder_of, is_on};
use crate::{protocol::SessionEntry, saver::Saver};

const MOST_PLACES: usize = 128;

#[derive(Default, Serialize, Deserialize)]
struct Given {
    sessions: Vec<Place>,
    folders: Vec<String>,
}

/// A place counts as long as the session stays in its folder.
#[derive(Serialize, Deserialize)]
struct Place {
    id: String,
    folder: String,
}

pub(in crate::runtime) struct Order {
    accounts: BTreeMap<String, Given>,
    saver: Saver,
}

/// The place of each thing that a person arranged. The others come after them.
#[derive(Default)]
pub(in crate::runtime) struct Ranks<'a> {
    sessions: HashMap<(&'a str, &'a str), usize>,
    folders: HashMap<&'a str, usize>,
}

impl Ranks<'_> {
    pub(in crate::runtime) fn session(&self, id: &str, folder: &str) -> usize {
        self.sessions
            .get(&(id, folder))
            .copied()
            .unwrap_or(usize::MAX)
    }

    pub(in crate::runtime) fn folder(&self, id: &str) -> usize {
        self.folders.get(id).copied().unwrap_or(usize::MAX)
    }
}

impl Order {
    pub(in crate::runtime) fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("session-order.json"),
            "the order of sessions",
        );
        Self { accounts, saver }
    }

    pub(in crate::runtime) fn ranks(&self, user: Option<&str>) -> Ranks<'_> {
        let Some(given) = self.accounts.get(user.unwrap_or_default()) else {
            return Ranks::default();
        };
        let sessions = given.sessions.iter().enumerate();
        let folders = given.folders.iter().enumerate();
        Ranks {
            sessions: sessions
                .map(|(rank, place)| ((place.id.as_str(), place.folder.as_str()), rank))
                .collect(),
            folders: folders.map(|(rank, id)| (id.as_str(), rank)).collect(),
        }
    }

    /// Puts sessions of this folder in the order in which they are named.
    pub(in crate::runtime) fn arrange(
        &mut self,
        user: Option<&str>,
        folder: &str,
        ids: &[String],
        entries: &[SessionEntry],
    ) {
        let ranks = self.ranks(user);
        let inside = entries.iter().filter(|entry| folder_of(entry) == folder);
        let mut inside = inside.map(|entry| entry.id.clone()).collect::<Vec<_>>();
        inside.sort_by_key(|id| ranks.session(id, folder));
        let moved = ids.iter().filter(|id| inside.contains(id)).cloned();
        let moved = moved.collect();
        rearrange(&mut inside, moved);
        let sessions = &mut self.given(user).sessions;
        sessions.retain(|place| place.folder != folder && !inside.contains(&place.id));
        sessions.extend(inside.into_iter().map(|id| Place {
            id,
            folder: folder.to_owned(),
        }));
        forget_oldest(sessions, |place| {
            entries.iter().any(|entry| entry.id == place.id)
        });
        self.saver.save_json(&self.accounts);
    }

    /// Puts folders of one computer in the order in which they are named.
    pub(in crate::runtime) fn arrange_folders(
        &mut self,
        user: Option<&str>,
        ids: &[String],
        entries: &[SessionEntry],
    ) {
        let listed = entries.iter().map(folder_of).collect::<Vec<_>>();
        let moved = ids.iter().filter(|id| listed.contains(id)).cloned();
        let folders = &mut self.given(user).folders;
        rearrange(folders, moved.collect());
        forget_oldest(folders, |id| listed.contains(id));
        self.saver.save_json(&self.accounts);
    }

    fn given(&mut self, user: Option<&str>) -> &mut Given {
        let user = user.unwrap_or_default().to_owned();
        self.accounts.entry(user).or_default()
    }

    /// A session that starts again after its computer did takes the place that it had.
    pub(in crate::runtime) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        let Some(given) = self.accounts.get_mut(user.unwrap_or_default()) else {
            return;
        };
        let restored = entries.iter().filter_map(|entry| {
            let before = entry.restored_from.as_deref()?;
            Some((before, entry))
        });
        let mut moved = false;
        for (before, entry) in restored {
            let mut places = given.sessions.iter_mut();
            let place =
                places.find(|place| place.id == before && is_on(&place.folder, device_of(entry)));
            if let Some(place) = place {
                place.id.clone_from(&entry.id);
                moved = true;
            }
        }
        if moved {
            keep_newest(&mut given.sessions, |place| place.id.as_str());
            self.saver.save_json(&self.accounts);
        }
    }

    pub(in crate::runtime) async fn saved(&self) {
        self.saver.saved().await;
    }
}

/// Gives these things the slots that they have now, in their new order. New ones follow the last.
fn rearrange(kept: &mut Vec<String>, mut moved: Vec<String>) {
    keep_newest(&mut moved, String::as_str);
    let slots = (0..kept.len()).filter(|slot| moved.contains(&kept[*slot]));
    let slots = slots.collect::<Vec<_>>();
    let end = slots.last().map_or(kept.len(), |last| last + 1);
    let mut moved = moved.into_iter();
    for (slot, id) in slots.into_iter().zip(moved.by_ref()) {
        kept[slot] = id;
    }
    kept.splice(end..end, moved);
}

/// Of things with the same name only the last one stays.
pub(super) fn keep_newest<T>(items: &mut Vec<T>, id: impl Fn(&T) -> &str) {
    let mut newest = BTreeSet::new();
    items.reverse();
    items.retain(|item| newest.insert(id(item).to_owned()));
    items.reverse();
}

/// Keeps the list short: what the person sees now goes last.
fn forget_oldest<T>(kept: &mut Vec<T>, seen: impl Fn(&T) -> bool) {
    while kept.len() > MOST_PLACES {
        let oldest = kept.iter().position(|one| !seen(one));
        kept.remove(oldest.unwrap_or_default());
    }
}
