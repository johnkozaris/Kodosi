mod days;
mod edits;
mod files;
mod pages;
mod search;
mod sync;

use std::{
    cell::LazyCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::Path,
};

use crate::{
    body::Body,
    book::{self, PAGES, PageEntry, Unit},
    chunks,
    contract::{LeafState, MOST_VIEW_PART_BYTES, MOST_VIEW_PARTS, Reach, ToNotes, ToView},
    date,
    store::{Receipt, Replica, Store},
};

use edits::{Edit, PartialEdit, Submitted};
use search::summarize;
pub use sync::Push;
use sync::Refusal;

const MOST_UNIT_BYTES: usize = 30 * 1024;
const MOST_SKETCH_UNIT_BYTES: usize = 256 * 1024;
const MOST_BOOK_LEAF_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default)]
pub struct Answer {
    pub frames: Vec<String>,
    pub artwork: Option<crate::ArtworkRequest>,
    pub changed: bool,
}

#[derive(Debug)]
struct PreparedPut {
    name: String,
    next: Replica,
    local: Unit,
    was: Body,
    body: Body,
    changed: bool,
}

#[derive(Debug)]
pub struct Notes {
    store: Store,
    epoch: String,
    submitted: VecDeque<(Receipt, Submitted)>,
    partials: BTreeMap<(String, String), PartialEdit>,
    reclaimed_files: VecDeque<(String, Unit)>,
    units: BTreeMap<String, Replica>,
    revs: BTreeMap<String, u32>,
    past: VecDeque<(String, u32, Body)>,
    past_pages: VecDeque<(u32, Vec<PageEntry>, Vec<String>)>,
    views: BTreeSet<String>,
    reply_id: u32,
    sending: Option<(String, Unit)>,
    pushed_last: String,
    refused: BTreeMap<String, Refusal>,
    full: bool,
    reach: Reach,
    told: Option<(Reach, bool, Option<String>)>,
    wrote: bool,
}

impl Notes {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let (store, mut units) = Store::open(folder)?;
        units.retain(|name, _| Unit::blank(name).is_some());
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(io::Error::other)?;
        let mut notes = Self {
            store,
            epoch: format!("{:032x}", u128::from_le_bytes(nonce)),
            submitted: VecDeque::new(),
            partials: BTreeMap::new(),
            reclaimed_files: VecDeque::new(),
            units,
            revs: BTreeMap::new(),
            past: VecDeque::new(),
            past_pages: VecDeque::new(),
            views: BTreeSet::new(),
            reply_id: 0,
            sending: None,
            pushed_last: String::new(),
            refused: BTreeMap::new(),
            full: false,
            reach: Reach::default(),
            told: None,
            wrote: false,
        };
        notes.resume_waiting(&mut Vec::new())?;
        notes.discard_unattached()?;
        Ok(notes)
    }

    pub fn unreadable(&self) -> usize {
        self.store.unread()
    }

    /// Keep the merged copy on disk before removing the original, even when it exceeds an edit limit.
    pub fn take_in(folder: &Path, from: &Path) -> io::Result<()> {
        let mut target = Self::open(folder)?;
        let source = Self::open(from)?;
        for (name, their) in &source.units {
            if matches!(their.local, Unit::Ink { .. }) {
                continue;
            }
            let Some(blank) = Unit::blank(name) else {
                continue;
            };
            if std::mem::discriminant(&their.local) != std::mem::discriminant(&blank) {
                continue;
            }
            let next = target
                .units
                .get(name)
                .cloned()
                .unwrap_or_else(|| Replica::new(blank));
            let mine = next.local.expanded(&target.units)?;
            let theirs = their.local.expanded(&source.units)?;
            let mut both = Unit::merged(&Unit::shared(&theirs, &mine), &theirs, &mine);
            if both != mine {
                target.archive(&mut both, &[&next.local])?;
                let old = target.write_local(name.clone(), next, both)?;
                target.retire(old)?;
            }
            source.store.forget(name)?;
        }
        if source.unreadable() == 0 {
            for (name, replica) in &source.units {
                if matches!(replica.local, Unit::Ink { .. }) {
                    source.store.forget(name)?;
                }
            }
        }
        drop(std::fs::remove_dir(from));
        Ok(())
    }

    pub fn frame(&mut self, frame: &str) -> io::Result<Answer> {
        if frame.len() > crate::MOST_FRAME_BYTES {
            return Ok(Answer::default());
        }
        let Ok(message) = serde_json::from_str::<ToNotes>(frame) else {
            return Ok(Answer::default());
        };
        self.wrote = false;
        let mut out = Vec::new();
        match message {
            ToNotes::Open { view, today } => {
                let Some(monday) = date::monday(&today) else {
                    return Ok(Answer::default());
                };
                self.views.insert(view.clone());
                self.carry(&today, &mut out)?;
                let pages = self.pages();
                let categories = self.categories();
                let (reach, unsent, oversized) = self.sync_state();
                self.told = Some((reach, unsent, oversized.clone()));
                let mut previews = BTreeMap::new();
                for page in &pages {
                    let leaf = format!("page:{}", page.id);
                    if let Some(Unit::Page { body }) = self.units.get(&leaf).map(|r| &r.local) {
                        previews.insert(leaf, summarize(body));
                    }
                }
                let mut used = serde_json::to_vec(&ToView::Book {
                    to: view.clone(),
                    epoch: self.epoch.clone(),
                    rev: self.rev(PAGES),
                    pages: pages.clone(),
                    categories: categories.clone(),
                    days: Vec::new(),
                    leaves: Vec::new(),
                    previews: Some(previews.clone()),
                    week: Some(monday.clone()),
                    full: self.full,
                    reach,
                    unsent,
                    oversized: oversized.clone(),
                })?
                .len();
                let days = self
                    .days()
                    .into_iter()
                    .take_while(|day| fits_opening(&mut used, day, MOST_BOOK_LEAF_BYTES / 2))
                    .collect();
                let mut leaves = Vec::new();
                let (days_here, deferred) = self.week(&monday);
                let mut week = deferred.is_empty().then_some(monday);
                for state in days_here {
                    if !fits_opening(&mut used, &state, MOST_BOOK_LEAF_BYTES) {
                        week = None;
                        break;
                    }
                    leaves.push(state);
                }
                let mut ordered_pages: Vec<_> = pages.iter().collect();
                ordered_pages.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then_with(|| b.updated_at.cmp(&a.updated_at))
                });
                for page in ordered_pages {
                    if let Some(state) = self.opening_leaf(format!("page:{}", page.id))
                        && fits_opening(&mut used, &state, MOST_BOOK_LEAF_BYTES)
                    {
                        previews.remove(&state.leaf);
                        leaves.push(state);
                    }
                }
                out.insert(
                    0,
                    ToView::Book {
                        to: view,
                        epoch: self.epoch.clone(),
                        rev: self.rev(PAGES),
                        pages,
                        categories,
                        days,
                        leaves,
                        previews: (!previews.is_empty()).then_some(previews),
                        week,
                        full: self.full,
                        reach,
                        unsent,
                        oversized,
                    },
                );
            }
            ToNotes::Week { view, monday } => {
                if date::monday(&monday).as_deref() == Some(monday.as_str()) {
                    let (leaves, deferred) = self.week(&monday);
                    out.push(ToView::Week {
                        to: view,
                        monday,
                        leaves,
                        deferred,
                    });
                }
            }
            ToNotes::GetLeaf { view: _, leaf } => {
                if book::unit_of(&leaf).is_some() && !self.awaiting_first_copy(&leaf) {
                    out.push(ToView::Leaf {
                        rev: self.rev(&leaf),
                        body: self.current_body(&leaf)?,
                        leaf,
                    });
                }
            }
            ToNotes::Edit {
                view,
                leaf,
                seq,
                epoch,
                base,
                restore,
                change,
            } => {
                if let Some(partial) = self.partials.get(&(view.clone(), leaf.clone()))
                    && partial.seq <= seq
                {
                    self.partials.remove(&(view.clone(), leaf.clone()));
                }
                let mine = Edit {
                    seq,
                    epoch,
                    base,
                    restore,
                    change,
                };
                self.edit(view, &leaf, mine, &mut out)?;
            }
            ToNotes::EditPart {
                view,
                leaf,
                seq,
                epoch,
                index,
                total,
                part,
            } => self.edit_part(view, leaf, seq, epoch, index, total, part, &mut out)?,
            ToNotes::Pages {
                view,
                epoch,
                base,
                pages,
                categories,
            } => {
                if epoch == self.epoch {
                    self.list(&view, base, pages, categories, &mut out)?;
                }
            }
            ToNotes::PutFile {
                view,
                id,
                name,
                mime,
                size,
                data,
            } => out.push(ToView::FileSaved {
                to: view,
                ok: self.put_file(&id, name, mime, size, data)?,
                id,
            }),
            ToNotes::GetFile { view, id } => self.get_file(view, &id, &mut out),
            ToNotes::Artwork(request) => {
                return Ok(Answer {
                    artwork: self.views.contains(&request.view).then_some(request),
                    ..Answer::default()
                });
            }
            ToNotes::DropFile { id } => self.reclaim_files(&[id])?,
            ToNotes::Search { view, query } => self.search(view, &query, &mut out),
            ToNotes::Close { view } => {
                self.views.remove(&view);
                self.partials.retain(|(v, _), _| v != &view);
            }
            ToNotes::Add { day, text } => self.add(&day, &text, &mut out)?,
        }
        Ok(Answer {
            frames: self.frames(&out)?,
            changed: std::mem::take(&mut self.wrote),
            artwork: None,
        })
    }

    fn said(&mut self, out: &[ToView]) -> Vec<String> {
        if self.views.is_empty() {
            return Vec::new();
        }
        self.frames(out).unwrap_or_default()
    }

    fn frames(&mut self, out: &[ToView]) -> io::Result<Vec<String>> {
        let mut frames = Vec::new();
        for message in out {
            let json = serde_json::to_string(message)?;
            if json.len() <= 2 * MOST_VIEW_PART_BYTES {
                frames.push(json);
                continue;
            }
            let mut rest = json.as_str();
            let mut parts = Vec::new();
            while !rest.is_empty() {
                let (part, tail) = rest.split_at(rest.floor_char_boundary(MOST_VIEW_PART_BYTES));
                parts.push(part);
                rest = tail;
            }
            let total = parts.len();
            if total > MOST_VIEW_PARTS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "oversized notebook reply",
                ));
            }
            self.reply_id = self.reply_id.wrapping_add(1);
            for (index, part) in parts.into_iter().enumerate() {
                let frame = ToView::Part {
                    id: self.reply_id,
                    index,
                    total,
                    part: part.to_owned(),
                };
                frames.push(serde_json::to_string(&frame)?);
            }
        }
        Ok(frames)
    }

    fn rev(&self, of: &str) -> u32 {
        self.revs.get(of).copied().unwrap_or(1)
    }

    fn stored_body(&self, leaf: &str) -> Body {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return Body::default();
        };
        match (self.units.get(&unit).map(|replica| &replica.local), day) {
            (Some(Unit::Page { body }), None) => body.clone(),
            (Some(Unit::Week { days }), Some(day)) => days.get(day).cloned().unwrap_or_default(),
            _ => Body::default(),
        }
    }

    fn current_body(&self, leaf: &str) -> io::Result<Body> {
        let rev = self.rev(leaf);
        if let Some((_, _, body)) = self
            .past
            .iter()
            .rev()
            .find(|(name, at, _)| name == leaf && *at == rev)
        {
            return Ok(body.clone());
        }
        chunks::body(self.stored_body(leaf), &self.units)
    }

    #[cfg(test)]
    fn body(&self, leaf: &str) -> Body {
        self.current_body(leaf).unwrap()
    }

    fn awaiting_first_copy(&self, leaf: &str) -> bool {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return false;
        };
        let Some(replica) = self.units.get(&unit) else {
            return false;
        };
        match (&replica.local, &replica.waiting, day) {
            (Unit::Page { body }, Some(_), None) => body.is_blank() && !replica.dirty,
            (Unit::Week { days }, Some((_, Unit::Week { days: incoming })), Some(day)) => {
                !days.contains_key(day) && incoming.contains_key(day)
            }
            _ => false,
        }
    }

    fn opening_leaf(&self, leaf: String) -> Option<LeafState> {
        let body = self.stored_body(&leaf);
        if body.ink.values().any(chunks::sealed)
            || (body.is_blank() && self.awaiting_first_copy(&leaf))
        {
            return None;
        }
        Some(LeafState {
            rev: self.rev(&leaf),
            leaf,
            body: chunks::body(body, &self.units).ok()?,
        })
    }

    fn prepare_put(&self, leaf: &str, body: Body, receipt: Option<Receipt>) -> Option<PreparedPut> {
        let (name, day) = book::unit_of(leaf)?;
        let blank = Unit::blank(&name)?;
        if !chunks::fits(&body) {
            return None;
        }
        let was = self.current_body(leaf).ok()?;
        let mut next = self
            .units
            .get(&name)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        let mut local = next.local.clone();
        let mut stored = body.clone();
        chunks::reuse(&mut stored, &was, &self.stored_body(leaf));
        match (&mut local, day) {
            (Unit::Page { body: page }, None) => *page = stored,
            (Unit::Week { days }, Some(day)) if body.is_blank() => {
                days.remove(day);
            }
            (Unit::Week { days }, Some(day)) => {
                days.insert(day.to_owned(), stored);
            }
            _ => return None,
        }
        if let Some(receipt) = receipt {
            next.record(receipt);
        }
        let changed = was != body;
        if changed {
            let only_removes = LazyCell::new(|| body.only_removes_from(&was));
            let fits = |sketches, limit| {
                local.edit_content(sketches).fits_edit(
                    Some(&next.local.edit_content(sketches)),
                    limit,
                    || *only_removes,
                )
            };
            if !fits(false, MOST_UNIT_BYTES)
                || ((local.has_sketch() || next.local.has_sketch())
                    && !fits(true, MOST_SKETCH_UNIT_BYTES))
            {
                return None;
            }
        }
        Some(PreparedPut {
            name,
            next,
            local,
            was,
            body,
            changed,
        })
    }

    fn commit_put(
        &mut self,
        leaf: &str,
        mut prepared: PreparedPut,
        record: bool,
    ) -> io::Result<()> {
        if !prepared.changed {
            if record {
                self.store.keep(&prepared.name, &prepared.next)?;
                self.units.insert(prepared.name, prepared.next);
            }
            return Ok(());
        }
        let sources = prepared
            .next
            .base
            .iter()
            .chain(&prepared.next.unanswered)
            .chain(std::iter::once(&prepared.next.local))
            .collect::<Vec<_>>();
        self.archive(&mut prepared.local, &sources)?;
        let old = self.write_local(prepared.name, prepared.next, prepared.local)?;
        self.turn(leaf, prepared.was, prepared.body);
        self.retire(old)
    }

    fn put(&mut self, leaf: &str, body: Body) -> io::Result<bool> {
        let Some(prepared) = self.prepare_put(leaf, body, None) else {
            return Ok(false);
        };
        self.commit_put(leaf, prepared, false)?;
        Ok(true)
    }

    fn write_local(
        &mut self,
        name: String,
        mut next: Replica,
        local: Unit,
    ) -> io::Result<BTreeSet<String>> {
        let mut old = chunks::referenced(&next);
        if !next.dirty {
            next.base = (next.version > 0).then(|| next.local.clone());
        }
        next.local = local;
        next.dirty = true;
        self.store.keep(&name, &next)?;
        for key in chunks::references(&next) {
            old.remove(key);
        }
        self.refused.remove(&name);
        self.units.insert(name, next);
        self.wrote = true;
        Ok(old)
    }

    fn archive(&mut self, unit: &mut Unit, previous: &[&Unit]) -> io::Result<()> {
        for (name, block) in chunks::archive(unit, previous, &self.units)? {
            if self.units.contains_key(&name) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "duplicate ink block",
                ));
            }
            let mut replica = Replica::new(block);
            replica.dirty = true;
            self.store.keep(&name, &replica)?;
            self.units.insert(name, replica);
        }
        Ok(())
    }

    fn references(&self, block: &str) -> bool {
        self.units
            .values()
            .any(|r| chunks::references(r).any(|name| name == block))
    }

    fn discard_unattached(&mut self) -> io::Result<()> {
        if self.store.unread() != 0 {
            return Ok(());
        }
        let unattached = self
            .units
            .iter()
            .filter(|(_, r)| {
                r.version == 0 && r.unanswered.is_empty() && matches!(r.local, Unit::Ink { .. })
            })
            .map(|(name, _)| name.clone())
            .collect();
        self.retire(unattached)
    }

    fn retire(&mut self, mut candidates: BTreeSet<String>) -> io::Result<()> {
        if candidates.is_empty() {
            return Ok(());
        }
        for replica in self.units.values() {
            for name in chunks::references(replica) {
                candidates.remove(name);
            }
            if candidates.is_empty() {
                return Ok(());
            }
        }
        for name in candidates {
            let Some(replica) = self.units.get(&name) else {
                continue;
            };
            if !matches!(replica.local, Unit::Ink { .. }) {
                continue;
            }
            if replica.version == 0 && replica.unanswered.is_empty() {
                self.store.forget(&name)?;
                self.units.remove(&name);
            } else if !replica.local.is_blank() {
                let mut next = replica.clone();
                next.local = Unit::Ink {
                    block: chunks::Block::default(),
                };
                next.dirty = true;
                self.store.keep(&name, &next)?;
                self.units.insert(name.clone(), next);
            }
            self.refused.remove(&name);
        }
        Ok(())
    }

    fn changed(
        &mut self,
        unit: &str,
        before: &Unit,
        after: &Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        match (before, after) {
            (
                Unit::Pages {
                    pages: before,
                    categories: before_cats,
                },
                Unit::Pages { pages, categories },
            ) if before != pages || before_cats != categories => {
                self.publish_pages(before.clone(), before_cats.clone(), out)?;
            }
            (Unit::Page { body: before }, Unit::Page { body }) if before != body => {
                let rev = self.turn(unit, before.clone(), body.clone());
                out.push(ToView::Leaf {
                    leaf: unit.to_owned(),
                    rev,
                    body: body.clone(),
                });
            }
            (Unit::Week { days: before }, Unit::Week { days }) => {
                let all: BTreeSet<&String> = before.keys().chain(days.keys()).collect();
                let mut changed = false;
                for day in all {
                    if before.get(day) != days.get(day) {
                        changed = true;
                        let leaf = format!("day:{day}");
                        let was = before.get(day).cloned().unwrap_or_default();
                        let body = days.get(day).cloned().unwrap_or_default();
                        let rev = self.turn(&leaf, was, body.clone());
                        out.push(ToView::Leaf { leaf, rev, body });
                    }
                }
                if changed {
                    out.push(ToView::Days { days: self.days() });
                }
            }
            (Unit::File { .. }, Unit::File { .. }) if before != after => {
                if let Some(id) = unit.strip_prefix("file:") {
                    out.push(ToView::FileChanged { id: id.to_owned() });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn fits_opening(used: &mut usize, item: &impl serde::Serialize, limit: usize) -> bool {
    let Ok(bytes) = serde_json::to_vec(item) else {
        return false;
    };
    let next = used.saturating_add(bytes.len() + 1);
    if next > limit {
        return false;
    }
    *used = next;
    true
}

#[cfg(test)]
mod tests;
