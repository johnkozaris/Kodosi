mod answers;
mod days;
mod edits;
mod files;
mod leaves;
mod list;
mod opening;
mod past;
mod search;
mod sync;
mod units;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::Path,
};

use answers::Landing;
pub use answers::{Landed, Reply};
use edits::Arriving;
use past::Past;
pub use sync::Push;
use sync::Refusal;

use crate::{
    body::Body,
    book::Unit,
    chunks,
    contract::{
        ArtworkRequest, MOST_FRAME_BYTES, MOST_VIEW_PART_BYTES, MOST_VIEW_PARTS, Question, Reach,
        SyncState, ToNotes, ToView,
    },
    store::{Receipt, Replica, Store},
};

#[derive(Debug, Default)]
pub struct Answer {
    pub frames: Vec<String>,
    pub outside: Option<Outside>,
    pub changed: bool,
}

/// What a view wants that is not in the notebook.
#[derive(Debug)]
pub enum Outside {
    /// It opened, and hears of the agents and the questions from now on.
    Opened,
    Artwork(ArtworkRequest),
    Ask(Question),
    AskAgain {
        id: String,
        target: String,
    },
    AskDone(String),
}

/// One person's notebook on this device. What a view hears of it is on the disk already.
#[derive(Debug)]
pub struct Notes {
    store: Store,
    units: BTreeMap<String, Replica>,
    /// Names this run. The numbers of another run mean nothing here.
    epoch: String,
    past: Past,
    views: BTreeSet<String>,
    /// What each view sent last for a page, before anything was merged into it.
    submitted: VecDeque<(Receipt, Body)>,
    arriving: Option<Arriving>,
    landed: Option<Landing>,
    reply_id: u32,
    sending: Option<(String, Unit)>,
    pushed_last: String,
    refused: BTreeMap<String, Refusal>,
    full: bool,
    reach: Reach,
    told: Option<SyncState>,
    wrote: bool,
}

impl Notes {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let (store, mut units) = Store::open(folder)?;
        units.retain(|name, _| Unit::blank(name).is_some());
        let mut notes = Self {
            store,
            units,
            epoch: chunks::random_name()?,
            past: Past::default(),
            views: BTreeSet::new(),
            submitted: VecDeque::new(),
            arriving: None,
            landed: None,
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
        let is_ink = |replica: &Replica| matches!(replica.local, Unit::Ink { .. });
        for (name, their) in &source.units {
            let Some(next) = target.replica(name) else {
                continue;
            };
            // The ink comes along with the pages that name it.
            if is_ink(their)
                || std::mem::discriminant(&their.local) != std::mem::discriminant(&next.local)
            {
                continue;
            }
            let mine = next.local.expanded(&target.units)?;
            let theirs = their.local.expanded(&source.units)?;
            let mut both = Unit::merged(&Unit::shared(&theirs, &mine), &theirs, &mine);
            if both != mine {
                target.archive(&mut both, &[&next.local])?;
                let old = target.write(name, next, both)?;
                target.retire(old)?;
            }
            source.store.forget(name)?;
        }
        if source.unreadable() == 0 {
            for (name, _) in source.units.iter().filter(|(_, replica)| is_ink(replica)) {
                source.store.forget(name)?;
            }
        }
        target.store.inherit_tools(&source.store);
        drop(std::fs::remove_dir(from));
        Ok(())
    }

    pub fn frame(&mut self, frame: &str) -> io::Result<Answer> {
        if frame.len() > MOST_FRAME_BYTES {
            return Ok(Answer::default());
        }
        let Ok(message) = serde_json::from_str::<ToNotes>(frame) else {
            return Ok(Answer::default());
        };
        self.wrote = false;
        let mut out = Vec::new();
        let mut outside = None;
        match message {
            ToNotes::Open { view, today } => {
                self.open_view(view, &today, &mut out)?;
                outside = Some(Outside::Opened);
            }
            ToNotes::Week { view: to, monday } => {
                let (leaves, deferred) = self.week(&monday);
                out.push(ToView::Week {
                    to,
                    monday,
                    leaves,
                    deferred,
                });
            }
            ToNotes::GetLeaf { leaf } => {
                if crate::book::unit_of(&leaf).is_some() && !self.awaiting_first_copy(&leaf) {
                    out.push(ToView::Leaf(self.state(leaf)?));
                }
            }
            ToNotes::Edit(edit) => self.edit(edit, &mut out)?,
            ToNotes::EditPart(piece) => self.edit_part(piece, &mut out)?,
            ToNotes::Pages {
                view,
                epoch,
                base,
                list,
            } => {
                if epoch == self.epoch {
                    self.relist(view, base, list, &mut out)?;
                }
            }
            ToNotes::GetFile { view: to, id } => out.push(self.file(to, id)),
            ToNotes::Artwork(request) if self.views.contains(&request.view) => {
                outside = Some(Outside::Artwork(request));
            }
            ToNotes::Ask(question) if self.views.contains(&question.view) => {
                outside = Some(Outside::Ask(question));
            }
            ToNotes::Artwork(_) | ToNotes::Ask(_) => {}
            ToNotes::AskAgain { id, target } => outside = Some(Outside::AskAgain { id, target }),
            ToNotes::AskDone { id } => outside = Some(Outside::AskDone(id)),
            ToNotes::TakeOff { leaf, rev } => self.take_off(&leaf, rev, &mut out)?,
            ToNotes::Search { view: to, query } => {
                let leaves = self.search(&query);
                out.push(ToView::SearchResult { to, query, leaves });
            }
            // The pens still write as they are now when there is no room on the disk for them.
            ToNotes::Tools(tools) => drop(self.store.keep_tools(&tools)),
            ToNotes::Close { view } => {
                self.views.remove(&view);
                self.arriving.take_if(|arriving| arriving.view == view);
            }
            ToNotes::Add { day, text } => self.add(&day, &text, &mut out)?,
        }
        Ok(Answer {
            frames: self.frames(&out)?,
            changed: std::mem::take(&mut self.wrote),
            outside,
        })
    }

    /// What every open view hears.
    pub fn tell(&mut self, out: &[ToView]) -> Vec<String> {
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
}

#[cfg(test)]
mod tests;
