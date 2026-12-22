use std::io;

use super::{Notes, search::summarize};
use crate::{
    body::Body,
    book,
    contract::{MOST_EDIT_BYTES, MOST_EDIT_PARTS, ToNotes, ToView},
    edit::{Changes, EditBase},
    merge,
    store::Receipt,
};

const MOST_PAST: usize = 96;

const MOST_PAST_OF_LEAF: usize = 12;

const MOST_PARTIAL_EDITS: usize = 4;

const MOST_PARTIAL_BYTES: usize = MOST_EDIT_BYTES;

pub(super) struct Edit {
    pub(super) seq: u32,
    pub(super) epoch: String,
    pub(super) base: EditBase,
    pub(super) restore: Option<Changes>,
    pub(super) change: Changes,
}

impl Edit {
    fn apply(self, base: Body, now: &Body) -> Option<(Body, Body)> {
        let from = match self.restore {
            Some(restore) => restore.apply(base)?,
            None => base,
        };
        let mine = self.change.apply(from.clone())?;
        let merged = if &from == now {
            let mut clean = mine.clone();
            clean.tidy();
            clean
        } else {
            merge::body(&from, &mine, now)
        };
        Some((mine, merged))
    }
}

#[derive(Debug)]
pub(super) enum Submitted {
    Revision(u32),
    BeforeMerge(Body),
}

#[derive(Debug)]
pub(super) struct PartialEdit {
    pub(super) seq: u32,
    epoch: String,
    total: u16,
    bytes: usize,
    parts: Vec<Option<String>>,
    rejected: bool,
}

impl Notes {
    pub(super) fn turn(&mut self, leaf: &str, before: Body, after: Body) -> u32 {
        let rev = self.rev(leaf);
        if !self.past.iter().any(|(of, at, _)| of == leaf && *at == rev) {
            self.remember(leaf, rev, before);
        }
        self.revs.insert(leaf.to_owned(), rev + 1);
        self.remember(leaf, rev + 1, after);
        rev + 1
    }

    fn remember(&mut self, leaf: &str, rev: u32, body: Body) {
        let of_leaf = self.past.iter().filter(|(of, _, _)| of == leaf).count();
        let oldest = if of_leaf >= MOST_PAST_OF_LEAF {
            self.past.iter().position(|(of, _, _)| of == leaf)
        } else {
            (self.past.len() >= MOST_PAST).then_some(0)
        };
        if let Some(oldest) = oldest {
            self.past.remove(oldest);
        }
        self.past.push_back((leaf.to_owned(), rev, body));
    }

    pub(super) fn at(&self, leaf: &str, rev: u32) -> Option<Body> {
        if rev == self.rev(leaf) {
            return self.current_body(leaf).ok();
        }
        self.past
            .iter()
            .find(|(of, at, _)| of == leaf && *at == rev)
            .map(|(_, _, body)| body.clone())
    }

    fn edit_base(&self, view: &str, leaf: &str, edit: &Edit) -> Option<Body> {
        if edit.epoch != self.epoch || (!self.views.contains(view) && edit.restore.is_none()) {
            return None;
        }
        match edit.base {
            EditBase::Revision(rev) => self.at(leaf, rev),
            EditBase::After { after } => {
                let (_, submitted) = self
                    .submitted
                    .iter()
                    .rev()
                    .find(|(r, _)| r.view == view && r.leaf == leaf && r.seq == after)?;
                match submitted {
                    Submitted::Revision(rev) => self.at(leaf, *rev),
                    Submitted::BeforeMerge(body) => Some(body.clone()),
                }
            }
        }
    }

    pub(super) fn edit(
        &mut self,
        view: String,
        leaf: &str,
        edit: Edit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let seq = edit.seq;
        if !book::is_id(&view) || seq == 0 {
            return Ok(());
        }
        let Some(seen) = self.seen_seq(&view, leaf) else {
            return Ok(());
        };
        if seen >= seq && edit.epoch == self.epoch {
            return self.acknowledge_retry(view, leaf, seq, out);
        }
        let Some(base) = self.edit_base(&view, leaf, &edit) else {
            return self.push_rebase(view, leaf, seq, out);
        };
        let now = self.current_body(leaf)?;
        let rev = self.rev(leaf);
        let receipt = Receipt {
            leaf: leaf.to_owned(),
            view: view.clone(),
            seq,
        };
        let prepared = edit.apply(base, &now).and_then(|(mine, merged)| {
            let put = self.prepare_put(leaf, merged, Some(receipt.clone()))?;
            Some((mine, put))
        });
        let Some((mine, prepared)) = prepared else {
            out.push(ToView::Full {
                to: view,
                leaf: leaf.to_owned(),
                seq,
                epoch: self.epoch.clone(),
                seen,
                rev,
                body: now,
            });
            return Ok(());
        };
        let staged_files = match self.stage_reclaimed_files(&now, &prepared.body) {
            Ok(staged) => staged,
            Err(ids) => {
                out.push(ToView::MissingFiles {
                    to: view,
                    leaf: leaf.to_owned(),
                    seq,
                    epoch: self.epoch.clone(),
                    seen,
                    rev,
                    body: now,
                    ids,
                });
                return Ok(());
            }
        };
        let merged = prepared.body.clone();
        let restored_files = self.commit_reclaimed_files(staged_files)?;
        self.commit_put(leaf, prepared, true)?;
        for id in restored_files {
            out.push(ToView::FileChanged { id });
        }
        let removed_files: Vec<String> = now
            .files
            .keys()
            .filter(|id| !merged.files.contains_key(*id))
            .cloned()
            .collect();
        self.reclaim_files(&removed_files)?;
        let rev = self.rev(leaf);
        let corrected = merged != mine;
        self.submitted
            .retain(|(r, _)| r.view != view || r.leaf != leaf);
        if self.submitted.len() == MOST_PAST {
            self.submitted.pop_front();
        }
        self.submitted.push_back((
            receipt,
            if corrected {
                Submitted::BeforeMerge(mine)
            } else {
                Submitted::Revision(rev)
            },
        ));
        let others = self.views.iter().any(|other| *other != view);
        out.push(ToView::Saved {
            to: view,
            epoch: self.epoch.clone(),
            leaf: leaf.to_owned(),
            seq,
            rev,
            body: corrected.then(|| merged.clone()),
        });
        if merged != now && others {
            out.push(ToView::Leaf {
                leaf: leaf.to_owned(),
                rev,
                body: merged.clone(),
            });
        }
        if leaf.starts_with("day:")
            && merged != now
            && (merged.ink.is_empty() != now.ink.is_empty()
                || merged.files.is_empty() != now.files.is_empty()
                || (merged.text != now.text
                    && (merged.is_blank() != now.is_blank()
                        || summarize(&merged) != summarize(&now))))
        {
            out.push(ToView::Days { days: self.days() });
        }
        Ok(())
    }

    pub(super) fn seen_seq(&self, view: &str, leaf: &str) -> Option<u32> {
        let (unit, _) = book::unit_of(leaf)?;
        let receipt = self.units.get(&unit).and_then(|replica| {
            replica
                .receipts
                .iter()
                .find(|r| r.view == view && r.leaf == leaf)
        });
        Some(receipt.map_or(0, |r| r.seq))
    }

    fn acknowledge_retry(
        &self,
        to: String,
        leaf: &str,
        seq: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        out.push(ToView::Saved {
            to,
            epoch: self.epoch.clone(),
            leaf: leaf.to_owned(),
            seq,
            rev: self.rev(leaf),
            body: Some(self.current_body(leaf)?),
        });
        Ok(())
    }

    fn push_rebase(
        &self,
        to: String,
        leaf: &str,
        seq: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(seen) = self.seen_seq(&to, leaf) else {
            return Ok(());
        };
        out.push(ToView::Rebase {
            to,
            leaf: leaf.to_owned(),
            seq,
            epoch: self.epoch.clone(),
            rev: self.rev(leaf),
            body: self.current_body(leaf)?,
            seen,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn edit_part(
        &mut self,
        view: String,
        leaf: String,
        seq: u32,
        epoch: String,
        index: u16,
        total: u16,
        part: String,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        if !book::is_id(&view)
            || seq == 0
            || total < 2
            || total > MOST_EDIT_PARTS
            || index >= total
            || part.is_empty()
        {
            return Ok(());
        }
        let Some(seen) = self.seen_seq(&view, &leaf) else {
            return Ok(());
        };
        if epoch != self.epoch {
            if index + 1 == total {
                return self.push_rebase(view, &leaf, seq, out);
            }
            return Ok(());
        }
        if seen >= seq {
            if index + 1 == total {
                return self.acknowledge_retry(view, &leaf, seq, out);
            }
            return Ok(());
        }
        let key = (view.clone(), leaf.clone());
        let reset = match self.partials.get(&key) {
            Some(existing) if existing.seq > seq => return Ok(()),
            Some(existing)
                if existing.seq == seq && existing.epoch == epoch && existing.total == total =>
            {
                if existing.rejected {
                    return Ok(());
                }
                false
            }
            _ => true,
        };
        if reset {
            self.partials.remove(&key);
            if self.partials.len() >= MOST_PARTIAL_EDITS
                && let Some(oldest) = self.partials.keys().next().cloned()
                && let Some(evicted) = self.partials.remove(&oldest)
                && !evicted.rejected
            {
                self.push_rebase(oldest.0, &oldest.1, evicted.seq, out)?;
            }
            self.partials.insert(
                key.clone(),
                PartialEdit {
                    seq,
                    epoch: epoch.clone(),
                    total,
                    bytes: 0,
                    parts: vec![None; usize::from(total)],
                    rejected: false,
                },
            );
        }
        let Some(entry) = self.partials.get_mut(&key) else {
            return Ok(());
        };
        let slot = usize::from(index);
        if let Some(prev) = &entry.parts[slot] {
            if prev == &part {
                return Ok(());
            }
            entry.rejected = true;
            entry.bytes = 0;
            entry.parts.clear();
            return self.push_rebase(view, &leaf, seq, out);
        }
        if entry.bytes.saturating_add(part.len()) > MOST_EDIT_BYTES {
            entry.rejected = true;
            entry.bytes = 0;
            entry.parts.clear();
            out.push(ToView::Full {
                to: view,
                leaf: leaf.clone(),
                seq,
                epoch: self.epoch.clone(),
                seen,
                rev: self.rev(&leaf),
                body: self.current_body(&leaf)?,
            });
            return Ok(());
        }
        let needed = part.len();
        while self.partial_bytes().saturating_add(needed) > MOST_PARTIAL_BYTES {
            let Some(victim) = self.partials.keys().find(|other| *other != &key).cloned() else {
                break;
            };
            if let Some(evicted) = self.partials.remove(&victim)
                && !evicted.rejected
            {
                self.push_rebase(victim.0, &victim.1, evicted.seq, out)?;
            }
        }
        let Some(entry) = self.partials.get_mut(&key) else {
            return Ok(());
        };
        entry.bytes += part.len();
        entry.parts[slot] = Some(part);
        if entry.parts.iter().any(Option::is_none) {
            if index + 1 == total {
                self.partials.remove(&key);
                return self.push_rebase(view, &leaf, seq, out);
            }
            return Ok(());
        }
        let Some(complete) = self.partials.remove(&key) else {
            return Ok(());
        };
        let mut assembled = String::with_capacity(complete.bytes);
        for piece in complete.parts.into_iter().flatten() {
            assembled.push_str(&piece);
        }
        let Ok(ToNotes::Edit {
            view: inner_view,
            leaf: inner_leaf,
            seq: inner_seq,
            epoch: inner_epoch,
            base,
            restore,
            change,
        }) = serde_json::from_str::<ToNotes>(&assembled)
        else {
            return self.push_rebase(view, &leaf, seq, out);
        };
        if inner_view != view || inner_leaf != leaf || inner_seq != seq || inner_epoch != epoch {
            return self.push_rebase(view, &leaf, seq, out);
        }
        self.edit(
            view,
            &leaf,
            Edit {
                seq,
                epoch,
                base,
                restore,
                change,
            },
            out,
        )
    }

    fn partial_bytes(&self) -> usize {
        self.partials.values().map(|entry| entry.bytes).sum()
    }
}
