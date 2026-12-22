use std::{cmp::Reverse, collections::BTreeMap, io};

use super::{Notes, search::summarize};
use crate::{
    book::{PAGES, Unit},
    chunks,
    contract::{Book, LeafState, ToView},
    date,
};

const MOST_BYTES: usize = 1024 * 1024;

/// Counts an item in if there is still room for it.
fn fits(used: &mut usize, item: &impl serde::Serialize, limit: usize) -> bool {
    let bytes = serde_json::to_vec(item).map_or(limit, |bytes| bytes.len() + 1);
    let fits = *used + bytes <= limit;
    if fits {
        *used += bytes;
    }
    fits
}

impl Notes {
    /// Tells a view the list, and as much of the calendar and the pages as fits into one message.
    pub(super) fn open_view(
        &mut self,
        view: String,
        today: &str,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(monday) = date::monday(today) else {
            return Ok(());
        };
        self.views.insert(view.clone());
        // Without room on the disk the tasks stay where they are, and the notebook opens all the same.
        drop(self.carry(today, out));
        let sync = self.sync_state();
        self.told = Some(sync.clone());
        let mut book = Book {
            to: view,
            epoch: self.epoch.clone(),
            rev: self.past.rev(PAGES),
            list: self.list().clone(),
            days: Vec::new(),
            leaves: Vec::new(),
            previews: BTreeMap::new(),
            week: Some(monday.clone()),
            full: self.full,
            sync,
        };
        for page in &book.list.pages {
            let leaf = format!("page:{}", page.id);
            if let Some(Unit::Page { body }) = self.units.get(&leaf).map(|unit| &unit.local) {
                book.previews.insert(leaf, summarize(body));
            }
        }
        let mut used = serde_json::to_vec(&book)?.len();
        book.days = self
            .days()
            .into_iter()
            .take_while(|day| fits(&mut used, day, MOST_BYTES / 2))
            .collect();
        let (days, deferred) = self.week(&monday);
        for state in days {
            if !fits(&mut used, &state, MOST_BYTES) {
                book.week = None;
                break;
            }
            book.leaves.push(state);
        }
        if !deferred.is_empty() {
            book.week = None;
        }
        let mut pages: Vec<_> = book.list.pages.iter().collect();
        pages.sort_by_key(|page| Reverse((page.pinned, page.updated_at)));
        for page in pages {
            if let Some(state) = self.at_hand(format!("page:{}", page.id))
                && fits(&mut used, &state, MOST_BYTES)
            {
                book.previews.remove(&state.leaf);
                book.leaves.push(state);
            }
        }
        out.insert(0, ToView::Book(book));
        Ok(())
    }

    /// The days of a week that are at hand, and the names of the others that have something on them.
    pub(super) fn week(&self, monday: &str) -> (Vec<LeafState>, Vec<String>) {
        let mut leaves = Vec::new();
        let mut deferred = Vec::new();
        if let Some(replica) = self.units.get(&format!("week:{monday}"))
            && let Unit::Week { days } = &replica.local
        {
            for day in days.keys() {
                let leaf = format!("day:{day}");
                match self.at_hand(leaf.clone()) {
                    Some(state) => leaves.push(state),
                    None => deferred.push(leaf),
                }
            }
            if let Some((_, Unit::Week { days: incoming })) = &replica.waiting {
                let new = incoming.keys().filter(|day| !days.contains_key(*day));
                deferred.extend(new.map(|day| format!("day:{day}")));
            }
        }
        (leaves, deferred)
    }

    /// A page without much ink. The others come when somebody turns to them.
    fn at_hand(&self, leaf: String) -> Option<LeafState> {
        let body = self.stored_body(&leaf);
        if body.ink.values().any(chunks::sealed)
            || (body.is_blank() && self.awaiting_first_copy(&leaf))
        {
            return None;
        }
        Some(LeafState {
            rev: self.past.rev(&leaf),
            leaf,
            body: chunks::expanded(body, &self.units).ok()?,
        })
    }
}
