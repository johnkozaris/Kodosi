use std::io;

use super::{Notes, search::summarize};
use crate::{
    body::Body,
    book,
    contract::{Edit, EditPart, MOST_EDIT_BYTES, MOST_EDIT_PARTS, ToNotes, ToView},
    edit::EditBase,
    merge,
    store::Receipt,
};

const MOST_SUBMITTED: usize = 96;

/// A long edit that is still coming in.
#[derive(Debug)]
pub(super) struct Arriving {
    pub(super) view: String,
    leaf: String,
    seq: u32,
    next: u16,
    text: String,
}

impl Notes {
    /// What this edit counts from, if that is still known.
    fn base(&self, edit: &Edit) -> Option<Body> {
        if edit.epoch != self.epoch {
            return None;
        }
        match edit.base {
            EditBase::Revision(rev) if rev == self.past.rev(&edit.leaf) => {
                self.body(&edit.leaf).ok()
            }
            EditBase::Revision(rev) => self.past.body(&edit.leaf, rev).cloned(),
            EditBase::After { after } => self
                .submitted
                .iter()
                .find(|(r, _)| r.view == edit.view && r.leaf == edit.leaf && r.seq == after)
                .map(|(_, body)| body.clone()),
        }
    }

    pub(super) fn edit(&mut self, edit: Edit, out: &mut Vec<ToView>) -> io::Result<()> {
        let Some(seen) = self.seen(&edit.view, &edit.leaf) else {
            return Ok(());
        };
        if !book::is_id(&edit.view) || edit.seq == 0 {
            return Ok(());
        }
        if seen >= edit.seq && edit.epoch == self.epoch {
            // It came once more because the view did not hear the answer.
            let now = self.state(edit.leaf)?;
            out.push(ToView::Saved {
                to: edit.view,
                epoch: self.epoch.clone(),
                leaf: now.leaf,
                seq: edit.seq,
                rev: now.rev,
                body: Some(now.body),
                lost: false,
            });
            return Ok(());
        }
        let Some(base) = self.base(&edit) else {
            return self.refuse_edit(edit.view, edit.leaf, edit.seq, false, out);
        };
        let Edit {
            view,
            leaf,
            seq,
            restore,
            change,
            bytes,
            ..
        } = edit;
        let base = match restore {
            Some(restore) => restore.apply(base),
            None => Some(base),
        };
        let Some((mine, base)) = base.and_then(|base| Some((change.apply(base.clone())?, base)))
        else {
            return self.refuse_edit(view, leaf, seq, true, out);
        };
        let bytes = bytes.unwrap_or_default();
        let brought: Vec<_> = bytes.keys().cloned().collect();
        for (id, data) in bytes {
            if let Some(meta) = mine.files.get(&id) {
                self.put_file(&id, meta, data)?;
            }
        }
        let now = self.body(&leaf)?;
        let mut merged = if base == now {
            let mut merged = mine.clone();
            merged.tidy();
            merged
        } else {
            merge::body(&base, &mine, &now)
        };
        let lost = self.without_bytes(&merged, &now);
        merged.lose(&lost);
        let receipt = Receipt {
            leaf: leaf.clone(),
            view: view.clone(),
            seq,
        };
        if !self.put(&leaf, merged.clone(), Some(receipt.clone()))? {
            self.drop_files(brought)?;
            return self.refuse_edit(view, leaf, seq, true, out);
        }
        let gone = now
            .files
            .keys()
            .filter(|id| !merged.files.contains_key(*id));
        self.drop_files(gone.cloned())?;

        let corrected = merged != mine;
        self.submitted
            .retain(|(r, _)| r.view != view || r.leaf != leaf);
        if self.submitted.len() == MOST_SUBMITTED {
            self.submitted.pop_front();
        }
        self.submitted.push_back((receipt, mine));
        let others = self.views.iter().any(|other| *other != view);
        out.push(ToView::Saved {
            to: view,
            epoch: self.epoch.clone(),
            leaf: leaf.clone(),
            seq,
            rev: self.past.rev(&leaf),
            body: corrected.then(|| merged.clone()),
            lost: !lost.is_empty(),
        });
        if merged == now {
            return Ok(());
        }
        let is_day = leaf.starts_with("day:");
        if others {
            out.push(ToView::Leaf(self.state(leaf)?));
        }
        if is_day && (merged.is_blank() != now.is_blank() || summarize(&merged) != summarize(&now))
        {
            out.push(ToView::Days { days: self.days() });
        }
        Ok(())
    }

    /// The last edit of a view that is in the page. Nothing if there is no such page.
    pub(super) fn seen(&self, view: &str, leaf: &str) -> Option<u32> {
        let (unit, _) = book::unit_of(leaf)?;
        let receipts = self.units.get(&unit).map(|replica| &replica.receipts);
        let receipt = receipts
            .into_iter()
            .flatten()
            .find(|r| r.view == view && r.leaf == leaf);
        Some(receipt.map_or(0, |r| r.seq))
    }

    /// Says why with the page as it is, so that the view can go on from there.
    fn refuse_edit(
        &self,
        to: String,
        leaf: String,
        seq: u32,
        full: bool,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(seen) = self.seen(&to, &leaf) else {
            return Ok(());
        };
        let now = self.state(leaf)?;
        out.push(ToView::Refused {
            to,
            epoch: self.epoch.clone(),
            leaf: now.leaf,
            seq,
            full,
            rev: now.rev,
            body: now.body,
            seen,
        });
        Ok(())
    }

    /// The pieces of an edit come in order and in one go. After a gap the view has to send it again.
    pub(super) fn edit_part(&mut self, piece: EditPart, out: &mut Vec<ToView>) -> io::Result<()> {
        let EditPart {
            view,
            leaf,
            seq,
            index,
            total,
            part,
            ..
        } = piece;
        if !(2..=MOST_EDIT_PARTS).contains(&total) || index >= total {
            return Ok(());
        }
        let last = index + 1 == total;
        let before = self.arriving.take();
        let mut arriving = if index == 0 {
            Arriving {
                view,
                leaf,
                seq,
                next: 0,
                text: String::new(),
            }
        } else if let Some(before) = before
            && (&before.view, &before.leaf, before.seq, before.next) == (&view, &leaf, seq, index)
        {
            before
        } else if last {
            return self.refuse_edit(view, leaf, seq, false, out);
        } else {
            return Ok(());
        };
        if arriving.text.len() + part.len() > MOST_EDIT_BYTES {
            return self.refuse_edit(arriving.view, arriving.leaf, seq, true, out);
        }
        arriving.text += &part;
        arriving.next += 1;
        if !last {
            self.arriving = Some(arriving);
            return Ok(());
        }
        match serde_json::from_str(&arriving.text) {
            Ok(ToNotes::Edit(edit))
                if (&edit.view, &edit.leaf, edit.seq)
                    == (&arriving.view, &arriving.leaf, arriving.seq) =>
            {
                self.edit(edit, out)
            }
            _ => self.refuse_edit(arriving.view, arriving.leaf, seq, false, out),
        }
    }
}
