use std::{cell::LazyCell, io};

use super::Notes;
use crate::{
    body::Body,
    book::{self, Unit},
    chunks,
    contract::LeafState,
    store::Receipt,
};

pub(super) const MOST_UNIT_BYTES: usize = 30 * 1024;
const MOST_SKETCH_UNIT_BYTES: usize = 256 * 1024;

impl Notes {
    /// The page as the disk has it, with its ink still in blocks.
    pub(super) fn stored_body(&self, leaf: &str) -> Body {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return Body::default();
        };
        match (self.units.get(&unit).map(|replica| &replica.local), day) {
            (Some(Unit::Page { body }), None) => body.clone(),
            (Some(Unit::Week { days }), Some(day)) => days.get(day).cloned().unwrap_or_default(),
            _ => Body::default(),
        }
    }

    pub(super) fn body(&self, leaf: &str) -> io::Result<Body> {
        match self.past.body(leaf, self.past.rev(leaf)) {
            Some(body) => Ok(body.clone()),
            None => chunks::expanded(self.stored_body(leaf), &self.units),
        }
    }

    pub(super) fn state(&self, leaf: String) -> io::Result<LeafState> {
        Ok(LeafState {
            rev: self.past.rev(&leaf),
            body: self.body(&leaf)?,
            leaf,
        })
    }

    /// Whether another device wrote this page and its ink is still on the way here.
    pub(super) fn awaiting_first_copy(&self, leaf: &str) -> bool {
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

    /// Saves a page together with the receipt of the edit that made it. Says no when it has no room.
    pub(super) fn put(
        &mut self,
        leaf: &str,
        body: Body,
        receipt: Option<Receipt>,
    ) -> io::Result<bool> {
        let Some((name, day)) = book::unit_of(leaf) else {
            return Ok(false);
        };
        let Some(mut next) = self.replica(&name).filter(|_| chunks::fits(&body)) else {
            return Ok(false);
        };
        let was = self.body(leaf)?;
        let answers = receipt.is_some();
        if let Some(receipt) = receipt {
            next.record(receipt);
        }
        if was == body {
            if answers {
                self.keep(&name, next)?;
            }
            return Ok(true);
        }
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
            _ => return Ok(false),
        }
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
            return Ok(false);
        }
        let sources: Vec<_> = next
            .base
            .iter()
            .chain(&next.unanswered)
            .chain([&next.local])
            .collect();
        self.archive(&mut local, &sources)?;
        let old = self.write(&name, next, local)?;
        self.past.turn(leaf, was, body);
        self.retire(old)?;
        Ok(true)
    }
}
