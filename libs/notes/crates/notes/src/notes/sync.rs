use std::{collections::BTreeSet, io, ops::Bound};

use super::{Notes, files::is_whole};
use crate::{
    book::{List, Unit},
    chunks,
    contract::{Reach, SyncState, ToView},
    store::Replica,
};

const MOST_UNANSWERED: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub unit: String,
    pub expected: u64,
    pub bytes: Vec<u8>,
}

/// Why a unit stays on this device until somebody changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Invalid,
    TooLarge,
}

impl Notes {
    pub fn full(&mut self, full: bool) -> Vec<String> {
        if full == self.full {
            return Vec::new();
        }
        self.full = full;
        self.tell(&[ToView::Room { full }])
    }

    pub fn reach(&mut self, reach: Reach) {
        self.reach = reach;
    }

    pub(super) fn sync_state(&self) -> SyncState {
        SyncState {
            reach: self.reach,
            unsent: self.units.values().any(|replica| replica.dirty),
            oversized: self
                .refused
                .iter()
                .find_map(|(name, why)| (*why == Refusal::TooLarge).then(|| name.clone())),
        }
    }

    pub fn sync(&mut self) -> Vec<String> {
        let now = self.sync_state();
        if self.told.as_ref() == Some(&now) {
            return Vec::new();
        }
        self.told = Some(now.clone());
        self.tell(&[ToView::Sync(now)])
    }

    /// Whether the other devices can have this unit now: what it names has to be there first.
    fn is_ready(&self, name: &str, replica: &Replica) -> bool {
        let there = |block| {
            self.units
                .get(block)
                .is_some_and(|r| r.version > 0 && !r.dirty && !r.local.is_blank())
        };
        replica.dirty
            && replica.waiting.is_none()
            && !self.refused.contains_key(name)
            && (!matches!(replica.local, Unit::Ink { .. })
                || replica.local.is_blank()
                || self.references(name))
            && replica.local.blocks().all(there)
    }

    pub fn push(&mut self) -> io::Result<Option<Push>> {
        if self.sending.is_some() {
            return Ok(None);
        }
        let (name, bytes) = loop {
            // Each one in its turn, so that a page that changes all the time keeps none waiting.
            let after = (Bound::Excluded(self.pushed_last.as_str()), Bound::Unbounded);
            let Some((name, replica)) = self
                .units
                .range::<str, _>(after)
                .chain(&self.units)
                .find(|(name, replica)| self.is_ready(name, replica))
            else {
                return Ok(None);
            };
            let (name, bytes) = (name.clone(), replica.local.for_sync()?);
            self.pushed_last.clone_from(&name);
            if let Some(bytes) = bytes {
                break (name, bytes);
            }
            self.refused.insert(name, Refusal::TooLarge);
        };
        let mut next = self.units[&name].clone();
        let expected = next.version;
        let sent = next.local.clone();
        if !next.unanswered.contains(&sent) {
            let mut expired = BTreeSet::new();
            if next.unanswered.len() == MOST_UNANSWERED {
                expired.extend(next.unanswered.remove(0).blocks().map(str::to_owned));
            }
            next.unanswered.push(sent.clone());
            self.keep(&name, next)?;
            self.retire(expired)?;
        }
        self.sending = Some((name.clone(), sent));
        Ok(Some(Push {
            unit: name,
            expected,
            bytes,
        }))
    }

    /// What is on its way to the other devices, which is over with this.
    fn sent(&mut self) -> Option<(String, Unit, Replica)> {
        let (name, sent) = self.sending.take()?;
        let replica = self.units.get(&name).cloned()?;
        Some((name, sent, replica))
    }

    pub fn pushed(&mut self, version: u64) -> io::Result<()> {
        let Some((name, sent, mut next)) = self.sent() else {
            return Ok(());
        };
        let old = chunks::referenced(&next);
        next.unanswered.clear();
        next.version = version;
        next.dirty = next.local != sent;
        next.base = next.dirty.then_some(sent);
        self.keep(&name, next)?;
        self.refused.remove(&name);
        self.retire(old)
    }

    pub fn dropped(&mut self, again: bool) -> io::Result<()> {
        if again {
            self.sending = None;
            Ok(())
        } else {
            self.refuse(Refusal::Invalid)
        }
    }

    pub fn too_large(&mut self) -> io::Result<()> {
        self.refuse(Refusal::TooLarge)
    }

    fn refuse(&mut self, why: Refusal) -> io::Result<()> {
        let Some((name, sent, mut next)) = self.sent() else {
            return Ok(());
        };
        if next.local == sent {
            self.refused.insert(name.clone(), why);
        }
        next.unanswered.retain(|unanswered| unanswered != &sent);
        self.keep(&name, next)?;
        self.retire(sent.blocks().map(str::to_owned).collect())
    }

    pub fn fetched(&mut self, unit: &str, version: u64, bytes: &[u8]) -> io::Result<Vec<String>> {
        let (Some(blank), Some(theirs)) = (Unit::blank(unit), Unit::decode(bytes)) else {
            return Ok(Vec::new());
        };
        let whole = match &theirs {
            Unit::File(file) => theirs == blank || is_whole(file),
            _ => theirs
                .blocks()
                .all(|name| matches!(Unit::blank(name), Some(Unit::Ink { .. }))),
        };
        if !whole || std::mem::discriminant(&theirs) != std::mem::discriminant(&blank) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        self.accept(unit, version, theirs, &mut out)?;
        if unit.starts_with("ink:") {
            self.resume_waiting(&mut out)?;
        }
        Ok(self.tell(&out))
    }

    /// Takes the pages whose last block of ink has come.
    pub(super) fn resume_waiting(&mut self, out: &mut Vec<ToView>) -> io::Result<()> {
        let ready: Vec<_> = self
            .units
            .iter()
            .filter_map(|(name, replica)| {
                let (version, pending) = replica.waiting.as_ref()?;
                (!pending.missing_ink(&self.units))
                    .then(|| (name.clone(), *version, pending.clone()))
            })
            .collect();
        for (name, version, unit) in ready {
            self.accept(&name, version, unit, out)?;
        }
        Ok(())
    }

    fn accept(
        &mut self,
        unit: &str,
        version: u64,
        theirs: Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(mut next) = self.replica(unit) else {
            return Ok(());
        };
        if version <= next.version || next.waiting.as_ref().is_some_and(|(v, _)| version < *v) {
            return Ok(());
        }
        let old = chunks::referenced(&next);
        if theirs.missing_ink(&self.units) {
            next.waiting = Some((version, theirs));
            self.keep(unit, next)?;
            return self.retire(old);
        }
        next.waiting = None;
        let sent = std::mem::take(&mut next.unanswered);
        let before = next.local.expanded(&self.units)?;
        let Ok(incoming) = theirs.expanded(&self.units) else {
            return Ok(());
        };
        if matches!(theirs, Unit::Ink { .. }) {
            if !theirs.is_blank() && !next.local.is_blank() && next.local != theirs {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "an ink block changed",
                ));
            }
            if !theirs.is_blank() || !self.references(unit) {
                next.local.clone_from(&theirs);
            }
        } else if theirs.is_blank() && self.unsent_words_need(unit, &next) {
            // It stays, and goes out again.
        } else if !next.dirty {
            next.local.clone_from(&theirs);
        } else if !sent.contains(&theirs) {
            let base = match &next.base {
                Some(unit) => unit.expanded(&self.units)?,
                None => Unit::shared(&before, &incoming),
            };
            let mut merged = Unit::merged(&base, &before, &incoming);
            if merged == incoming {
                next.local.clone_from(&theirs);
            } else if merged != before {
                self.archive(&mut merged, &[&next.local, &theirs])?;
                next.local = merged;
            }
        }
        if let (Unit::Pages(was), Unit::Pages(list)) = (&before, &mut next.local) {
            self.bring_back(was, list);
        }
        next.version = version;
        next.dirty = next.local != theirs;
        next.base = next.dirty.then_some(theirs);
        let after = next.local.expanded(&self.units)?;
        self.keep(unit, next)?;
        self.sending.take_if(|(name, _)| name == unit);
        self.refused.remove(unit);
        self.changed(unit, before, after, out)?;
        self.retire(old)
    }

    /// Whether this is a page with words that no other device has yet, or an attachment of one.
    fn unsent_words_need(&self, unit: &str, replica: &Replica) -> bool {
        match unit.split_once(':') {
            Some(("page", _)) => replica.dirty && !replica.local.is_blank(),
            Some(("file", id)) => self.units.values().any(|page| {
                let mut bodies = page.local.bodies();
                page.dirty && bodies.any(|body| body.files.contains_key(id))
            }),
            _ => false,
        }
    }

    /// A page that another device removed comes back when it has words that were not sent yet.
    fn bring_back(&self, was: &List, list: &mut List) {
        for (at, page) in was.pages.iter().enumerate() {
            let name = format!("page:{}", page.id);
            let unsent = self.units.get(&name);
            if unsent.is_some_and(|replica| self.unsent_words_need(&name, replica))
                && !list.pages.iter().any(|left| left.id == page.id)
            {
                list.pages.insert(at.min(list.pages.len()), page.clone());
            }
        }
    }

    /// Tells the views what another device changed.
    fn changed(
        &mut self,
        unit: &str,
        before: Unit,
        after: Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        if before == after {
            return Ok(());
        }
        match (before, after) {
            (Unit::Pages(before), _) => self.publish_list(before, None, out)?,
            (Unit::Page { body: was }, Unit::Page { body }) => {
                self.past.turn(unit, was, body);
                out.push(ToView::Leaf(self.state(unit.to_owned())?));
            }
            (Unit::Week { days: mut before }, Unit::Week { mut days }) => {
                let all: BTreeSet<_> = before.keys().chain(days.keys()).cloned().collect();
                for day in all {
                    let (was, body) = (before.remove(&day), days.remove(&day));
                    if was != body {
                        let leaf = format!("day:{day}");
                        self.past
                            .turn(&leaf, was.unwrap_or_default(), body.unwrap_or_default());
                        out.push(ToView::Leaf(self.state(leaf)?));
                    }
                }
                out.push(ToView::Days { days: self.days() });
            }
            (Unit::File(_), _) => out.push(ToView::FileChanged {
                id: unit.trim_start_matches("file:").to_owned(),
            }),
            _ => {}
        }
        Ok(())
    }

    pub fn start_over(&mut self) -> io::Result<()> {
        self.sending = None;
        self.refused.clear();
        for (name, replica) in self.units.clone() {
            let next = Replica {
                receipts: replica.receipts,
                dirty: !replica.local.is_blank(),
                ..Replica::new(replica.local)
            };
            self.keep(&name, next)?;
        }
        self.discard_unattached()
    }

    pub fn versions(&self) -> impl Iterator<Item = (&str, u64)> {
        self.units
            .iter()
            .map(|(name, replica)| (name.as_str(), replica.version))
    }
}
