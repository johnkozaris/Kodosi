use std::{
    collections::BTreeSet,
    io,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{Notes, leaves::MOST_UNIT_BYTES};
use crate::{
    body::{Body, subsequence},
    book::{self, List, PAGES, Unit},
    contract::{MOST_CATEGORY_CHARS, MOST_NAME_CHARS, MOST_PAGES, ToView},
    merge,
};

const MOST_CATEGORIES: usize = 64;

static EMPTY: List = List {
    pages: Vec::new(),
    categories: Vec::new(),
};

/// Leaves out what cannot stand in one short line.
fn clean(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .take(limit)
        .collect()
}

impl Notes {
    pub(super) fn list(&self) -> &List {
        match self.units.get(PAGES).map(|replica| &replica.local) {
            Some(Unit::Pages(list)) => list,
            _ => &EMPTY,
        }
    }

    /// Takes the list of a view, which it changed from the one with the number `base`.
    pub(super) fn relist(
        &mut self,
        view: String,
        base: u32,
        mut mine: List,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let now = self.list().clone();
        let most_categories = now.categories.len().max(MOST_CATEGORIES);
        let mut seen = BTreeSet::new();
        mine.pages
            .retain(|page| book::is_id(&page.id) && seen.insert(page.id.clone()));
        for page in &mut mine.pages {
            page.name = clean(&page.name, MOST_NAME_CHARS);
            page.category = clean(page.category.trim(), MOST_CATEGORY_CHARS);
        }
        let mut names = BTreeSet::new();
        for name in &mut mine.categories {
            *name = clean(name.trim(), MOST_CATEGORY_CHARS);
        }
        mine.categories
            .retain(|name| !name.is_empty() && names.insert(name.clone()));
        mine.categories.truncate(most_categories);

        // From a base that nobody knows any more, nothing counts as removed.
        let was = if base == self.past.rev(PAGES) {
            Some(&now)
        } else {
            self.past.list(base)
        };
        let mut merged = merge::list(was.unwrap_or(&EMPTY), &mine, &now);
        // A view counts only the notes that it knows of, so two of them can go over the limit together.
        if merged.pages.len() > (2 * MOST_PAGES).max(now.pages.len()) {
            merged.pages.clone_from(&now.pages);
        }
        merged.categories.truncate(most_categories);
        if merged != now
            && let Some(next) = self.replica(PAGES)
        {
            let only_removes = subsequence(&now.pages, &merged.pages)
                && subsequence(&now.categories, &merged.categories);
            let local = Unit::Pages(merged);
            if local.fits_edit(Some(&next.local), MOST_UNIT_BYTES, || only_removes) {
                self.write(PAGES, next, local)?;
            }
        }
        self.publish_list(now, Some(view), out)
    }

    /// Says in the list that somebody wrote on this page now.
    pub(super) fn touch(&mut self, leaf: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let (before, mut list) = (self.list().clone(), self.list().clone());
        let page = list
            .pages
            .iter_mut()
            .find(|page| leaf.strip_prefix("page:") == Some(&page.id));
        if let (Some(page), Some(next)) = (page, self.replica(PAGES)) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            page.updated_at = now.map_or(0, |now| now.as_millis() as i64);
            self.write(PAGES, next, Unit::Pages(list))?;
            self.publish_list(before, None, out)?;
        }
        Ok(())
    }

    /// Lists from here and from other devices both come here once they are on the disk. Only then
    /// can the pages that left the list, and their attachments, go.
    pub(super) fn publish_list(
        &mut self,
        before: List,
        by: Option<String>,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let list = self.list().clone();
        let kept: BTreeSet<_> = list.pages.iter().map(|page| &page.id).collect();
        let removed: Vec<_> = before
            .pages
            .iter()
            .filter(|page| !kept.contains(&page.id))
            .map(|page| format!("page:{}", page.id))
            .collect();
        self.past.turn_list(before);
        out.push(ToView::Pages {
            epoch: self.epoch.clone(),
            rev: self.past.rev(PAGES),
            by,
            list,
        });
        for leaf in removed {
            let files = self.body(&leaf)?.files.into_keys();
            self.put(&leaf, Body::default(), None)?;
            self.drop_files(files)?;
        }
        Ok(())
    }
}
