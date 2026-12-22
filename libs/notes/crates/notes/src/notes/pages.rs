use std::{collections::BTreeSet, io};

use super::{MOST_UNIT_BYTES, Notes};
use crate::{
    body::{Body, subsequence},
    book::{self, PAGES, PageEntry, Unit},
    contract::{MOST_CATEGORY_CHARS, MOST_NAME_CHARS, MOST_PAGES, ToView},
    merge,
    store::Replica,
};

const MOST_CATEGORIES: usize = 64;

const MOST_PAST_LISTS: usize = 16;

impl Notes {
    pub(super) fn pages(&self) -> Vec<PageEntry> {
        match self.units.get(PAGES).map(|replica| &replica.local) {
            Some(Unit::Pages { pages, .. }) => pages.clone(),
            _ => Vec::new(),
        }
    }

    pub(super) fn categories(&self) -> Vec<String> {
        match self.units.get(PAGES).map(|replica| &replica.local) {
            Some(Unit::Pages { categories, .. }) => categories.clone(),
            _ => Vec::new(),
        }
    }

    // Local edits and incoming sync both arrive here after the list is durable.
    // Only then can removed bodies and their attachments be retired.
    pub(super) fn publish_pages(
        &mut self,
        before: Vec<PageEntry>,
        before_cats: Vec<String>,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let pages = self.pages();
        let removed = before
            .iter()
            .filter(|page| !pages.iter().any(|kept| kept.id == page.id))
            .map(|page| format!("page:{}", page.id))
            .collect::<Vec<_>>();
        let rev = self.rev(PAGES);
        if self.past_pages.len() == MOST_PAST_LISTS {
            self.past_pages.pop_front();
        }
        self.past_pages.push_back((rev, before, before_cats));
        self.revs.insert(PAGES.to_owned(), rev + 1);
        out.push(ToView::Pages {
            epoch: self.epoch.clone(),
            rev: rev + 1,
            pages,
            categories: self.categories(),
        });

        let mut files = Vec::new();
        for leaf in removed {
            files.extend(self.current_body(&leaf)?.files.into_keys());
            self.put(&leaf, Body::default())?;
        }
        self.reclaim_files(&files)
    }

    pub(super) fn list(
        &mut self,
        view: &str,
        base: u32,
        mut pages: Vec<PageEntry>,
        categories: Option<Vec<String>>,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let clean = |text: &str, limit| {
            text.chars()
                .filter(|ch| !ch.is_control())
                .take(limit)
                .collect()
        };
        let mut seen = BTreeSet::new();
        pages.retain(|page| book::is_id(&page.id) && seen.insert(page.id.clone()));
        for page in &mut pages {
            page.name = clean(&page.name, MOST_NAME_CHARS);
            page.category = clean(page.category.trim(), MOST_CATEGORY_CHARS);
        }
        let now = self.pages();
        let now_cats = self.categories();
        let (was, was_cats) = if !self.views.contains(view) {
            (&[][..], &[][..])
        } else if base == self.rev(PAGES) {
            (now.as_slice(), now_cats.as_slice())
        } else {
            self.past_pages
                .iter()
                .find(|(rev, _, _)| *rev == base)
                .map(|(_, pages, cats)| (pages.as_slice(), cats.as_slice()))
                .unwrap_or_default()
        };
        let mut merged = merge::pages(was, &pages, &now);
        if merged.len() > MOST_PAGES.max(now.len()) {
            merged.clone_from(&now);
        }
        let cat_cap = now_cats.len().max(MOST_CATEGORIES);
        let mut merged_cats = if let Some(categories) = categories {
            let mut mine = Vec::new();
            for category in categories {
                let name: String = clean(category.trim(), MOST_CATEGORY_CHARS);
                if !name.is_empty() && !mine.contains(&name) {
                    mine.push(name);
                    if mine.len() == cat_cap {
                        break;
                    }
                }
            }
            merge::categories(was_cats, &mine, &now_cats)
        } else {
            now_cats.clone()
        };
        merged_cats.truncate(cat_cap);
        if merged != now || merged_cats != now_cats {
            let local = Unit::Pages {
                pages: merged,
                categories: merged_cats,
            };
            let current = self.units.get(PAGES);
            if local.fits_edit(current.map(|r| &r.local), MOST_UNIT_BYTES, || {
                matches!(&local, Unit::Pages { pages, categories }
                    if subsequence(&now, pages) && subsequence(&now_cats, categories))
            }) {
                let next = current.cloned().unwrap_or_else(|| {
                    Replica::new(Unit::Pages {
                        pages: Vec::new(),
                        categories: Vec::new(),
                    })
                });
                self.write_local(PAGES.to_owned(), next, local)?;
            }
        }
        self.publish_pages(now, now_cats, out)
    }
}
