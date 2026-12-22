use std::{collections::BTreeSet, io, ops::Bound};

use super::{Notes, files::valid_file};
use crate::{
    book::Unit,
    chunks,
    contract::{Reach, ToView},
    store::Replica,
};

const MOST_UNANSWERED: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub unit: String,
    pub expected: u64,
    pub bytes: Vec<u8>,
}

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
        self.said(&[ToView::Room { full }])
    }

    pub fn reach(&mut self, reach: Reach) {
        self.reach = reach;
    }

    pub(super) fn sync_state(&self) -> (Reach, bool, Option<String>) {
        let unsent = self.units.values().any(|replica| replica.dirty);
        let oversized = self
            .refused
            .iter()
            .find_map(|(name, why)| (*why == Refusal::TooLarge).then(|| name.clone()));
        (self.reach, unsent, oversized)
    }

    pub fn sync(&mut self) -> Vec<String> {
        let now = self.sync_state();
        if self.told.as_ref() == Some(&now) {
            return Vec::new();
        }
        self.told = Some(now.clone());
        let (reach, unsent, oversized) = now;
        self.said(&[ToView::Sync {
            reach,
            unsent,
            oversized,
        }])
    }

    pub fn push(&mut self) -> io::Result<Option<Push>> {
        if self.sending.is_some() {
            return Ok(None);
        }
        let (name, bytes) = loop {
            let after = (Bound::Excluded(self.pushed_last.as_str()), Bound::Unbounded);
            let Some((name, replica)) = self
                .units
                .range::<str, _>(after)
                .chain(self.units.iter())
                .find(|(name, replica)| {
                    replica.dirty
                        && replica.waiting.is_none()
                        && !self.refused.contains_key(*name)
                        && (!matches!(replica.local, Unit::Ink { .. })
                            || replica.local.is_blank()
                            || self.references(name))
                        && replica.local.blocks().all(|key| {
                            self.units
                                .get(key)
                                .is_some_and(|r| r.version > 0 && !r.dirty && !r.local.is_blank())
                        })
                })
            else {
                return Ok(None);
            };
            if let Some(bytes) = replica.local.for_sync()? {
                break (name.clone(), bytes);
            }
            self.refused.insert(name.clone(), Refusal::TooLarge);
            self.pushed_last.clone_from(name);
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(None);
        };
        let mut expired = BTreeSet::new();
        if !replica.unanswered.contains(&replica.local) {
            let mut next = replica.clone();
            if next.unanswered.len() == MOST_UNANSWERED {
                expired.extend(next.unanswered.remove(0).blocks().map(str::to_owned));
            }
            next.unanswered.push(next.local.clone());
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        let expected = replica.version;
        let sent = replica.local.clone();
        self.retire(expired)?;
        self.sending = Some((name.clone(), sent));
        self.pushed_last.clone_from(&name);
        Ok(Some(Push {
            unit: name,
            expected,
            bytes,
        }))
    }

    pub fn pushed(&mut self, version: u64) -> io::Result<()> {
        let Some((name, sent)) = self.sending.take() else {
            return Ok(());
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(());
        };
        let old = chunks::referenced(replica);
        let mut next = replica.clone();
        next.unanswered.clear();
        next.version = version;
        next.dirty = next.local != sent;
        next.base = next.dirty.then_some(sent);
        self.store.keep(&name, &next)?;
        *replica = next;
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
        let Some((name, sent)) = self.sending.take() else {
            return Ok(());
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(());
        };
        let expired = sent.blocks().map(str::to_owned).collect();
        if replica.unanswered.contains(&sent) {
            let mut next = replica.clone();
            next.unanswered.retain(|unanswered| unanswered != &sent);
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        if replica.local == sent {
            self.refused.insert(name, why);
        }
        self.retire(expired)
    }

    pub fn fetched(&mut self, unit: &str, version: u64, bytes: &[u8]) -> io::Result<Vec<String>> {
        let Some(blank) = Unit::blank(unit) else {
            return Ok(Vec::new());
        };
        let Some(theirs) = Unit::decode(bytes) else {
            return Ok(Vec::new());
        };
        if let Unit::File { size, data, .. } = &theirs
            && theirs != blank
            && !valid_file(*size, data)
        {
            return Ok(Vec::new());
        }
        if std::mem::discriminant(&theirs) != std::mem::discriminant(&blank)
            || theirs
                .blocks()
                .any(|key| !matches!(Unit::blank(key), Some(Unit::Ink { .. })))
        {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        self.accept(unit, version, theirs, &mut out)?;
        if unit.starts_with("ink:") {
            self.resume_waiting(&mut out)?;
        }
        Ok(self.said(&out))
    }

    pub(super) fn resume_waiting(&mut self, out: &mut Vec<ToView>) -> io::Result<()> {
        let ready = self
            .units
            .iter()
            .filter_map(|(name, r)| {
                let (version, pending) = r.waiting.as_ref()?;
                (!pending.missing_ink(&self.units))
                    .then(|| (name.clone(), *version, pending.clone()))
            })
            .collect::<Vec<_>>();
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
        let Some(blank) = Unit::blank(unit) else {
            return Ok(());
        };
        let mut next = self
            .units
            .get(unit)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        if version <= next.version || next.waiting.as_ref().is_some_and(|(v, _)| version < *v) {
            return Ok(());
        }
        let old = chunks::referenced(&next);
        if theirs.missing_ink(&self.units) {
            next.waiting = Some((version, theirs));
            self.store.keep(unit, &next)?;
            self.units.insert(unit.to_owned(), next);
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
        next.version = version;
        next.dirty = next.local != theirs;
        next.base = next.dirty.then_some(theirs);
        let after = next.local.expanded(&self.units)?;
        self.store.keep(unit, &next)?;
        self.units.insert(unit.to_owned(), next);
        self.sending.take_if(|(name, _)| name == unit);
        self.refused.remove(unit);
        self.changed(unit, &before, &after, out)?;
        self.retire(old)
    }

    pub fn start_over(&mut self) -> io::Result<()> {
        self.sending = None;
        self.refused.clear();
        for (name, replica) in &mut self.units {
            let mut next = replica.clone();
            next.unanswered.clear();
            next.waiting = None;
            next.version = 0;
            next.base = None;
            next.dirty = !next.local.is_blank();
            self.store.keep(name, &next)?;
            *replica = next;
        }
        self.discard_unattached()
    }

    pub fn versions(&self) -> impl Iterator<Item = (&str, u64)> {
        self.units
            .iter()
            .map(|(name, replica)| (name.as_str(), replica.version))
    }
}
