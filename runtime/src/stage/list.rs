//! How the stage follows the list of sessions: which leave it, which come back after a restart, and what it keeps for
//! the next start.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Departure, Effect, Listed, MOST, MOST_DEPARTURES, MOST_SAVED_PINS, MOST_SAVED_SESSIONS, Origin,
    Saved, Selection, Stage,
};

/// The list of sessions as the stage asks it.
struct List<'a> {
    by_id: BTreeMap<&'a str, &'a Listed>,
    /// The sessions of this computer, by the session that each goes on from.
    local: BTreeMap<&'a str, &'a Listed>,
    /// The same for the others, where the owner and the computer count too.
    remote: BTreeMap<(&'a str, &'a str, &'a str), &'a Listed>,
}

impl<'a> List<'a> {
    fn of(sessions: &'a [Listed]) -> Self {
        let mut by_id = BTreeMap::new();
        let mut local = BTreeMap::new();
        let mut remote = BTreeMap::new();
        for session in sessions {
            by_id.insert(session.id.as_str(), session);
            if let Some(before) = session.restored_from.as_deref() {
                if session.local {
                    local.entry(before).or_insert(session);
                } else if let (Some(owner), Some(host)) =
                    (session.owner.as_deref(), session.host.as_deref())
                {
                    remote.entry((before, owner, host)).or_insert(session);
                }
            }
        }
        Self {
            by_id,
            local,
            remote,
        }
    }

    fn get(&self, id: &str) -> Option<&'a Listed> {
        self.by_id.get(id).copied()
    }

    /// The session that `id` goes on in after a restart.
    fn restart(&self, id: &str, origin: Option<&Origin>) -> Option<&'a Listed> {
        self.local.get(id).copied().or_else(|| {
            let (owner, host) = origin?.identity()?;
            self.remote.get(&(id, owner, host)).copied()
        })
    }
}

fn ids(sessions: &[Listed], which: impl Fn(&Listed) -> bool) -> BTreeSet<String> {
    let chosen = sessions.iter().filter(|session| which(session));
    chosen.map(|session| session.id.clone()).collect()
}

impl Stage {
    pub(super) fn follow_list(&mut self, sessions: &[Listed], effects: &mut Vec<Effect>) {
        let list = List::of(sessions);
        self.rename_waiting(&list);
        self.let_go(&list);
        self.follow_pins(&list);
        self.showing = ids(sessions, |session| session.shows_canvas);
        self.hidden = ids(sessions, |session| session.hidden);
        self.local = ids(sessions, |session| session.local);
        self.canvases_left_open.retain(|id| list.get(id).is_some());
        self.closing.retain(|id| list.get(id).is_some());
        let mut arrived = self.bring_back(&list);
        arrived.extend(self.restore(&list));
        self.select_after();
        if !arrived.is_empty() {
            effects.push(Effect::Arrived { ids: arrived });
        }
    }

    /// The sessions of the last start that restarted meanwhile are waited for under their new ids.
    fn rename_waiting(&mut self, list: &List<'_>) {
        let rename = |id: &mut String| {
            if let Some(next) = list.restart(id, self.origins.get(id)) {
                id.clone_from(&next.id);
            }
        };
        self.waiting.iter_mut().for_each(rename);
        self.saved_order.iter_mut().for_each(rename);
        if let Some(target) = &mut self.waiting_selected {
            rename(&mut target.id);
        }
    }

    /// Takes away what the list hides now, does not have any more, or has under another id.
    fn let_go(&mut self, list: &List<'_>) {
        for place in (0..self.staged.len()).rev() {
            let id = self.staged[place].clone();
            if let Some(session) = list.get(&id) {
                if session.hidden && !self.hidden.contains(&id) {
                    self.dismiss(&id);
                    continue;
                }
                self.origins.insert(id.clone(), session.origin());
                if list.restart(&id, self.origins.get(&id)).is_none() {
                    continue;
                }
            }
            if self.origins.contains_key(&id) {
                self.depart(&id, place);
            } else {
                self.dismiss(&id);
            }
        }
    }

    fn follow_pins(&mut self, list: &List<'_>) {
        let mut pins = Vec::with_capacity(self.pins.len());
        for id in &self.pins {
            let next = list
                .restart(id, self.origins.get(id))
                .or_else(|| list.get(id));
            let pinned = if let Some(session) = next {
                self.origins.insert(session.id.clone(), session.origin());
                &session.id
            } else {
                id
            };
            if !pins.contains(pinned) {
                pins.push(pinned.clone());
            }
        }
        self.pins = pins;
    }

    /// Puts the sessions that left and go on after a restart back in their places.
    fn bring_back(&mut self, list: &List<'_>) -> Vec<String> {
        let mut arrived = Vec::new();
        for departure in self.departures.clone().into_iter().rev() {
            let Some(next) = list.restart(&departure.id, self.origins.get(&departure.id)) else {
                continue;
            };
            self.departures.retain(|kept| kept.id != departure.id);
            if next.hidden || self.on_stage(&next.id) || self.staged.len() >= MOST {
                continue;
            }
            self.staged
                .insert(departure.place.min(self.staged.len()), next.id.clone());
            self.origins.insert(next.id.clone(), next.origin());
            if let Some(target) = &mut self.waiting_selected
                && target.id == departure.id
            {
                target.id = next.id.clone();
            }
            arrived.push(next.id.clone());
        }
        arrived
    }

    /// Shows the sessions of the last start that the list has by now.
    fn restore(&mut self, list: &List<'_>) -> Vec<String> {
        let restored = self
            .waiting
            .iter()
            .filter(|id| list.get(id).is_some_and(|session| !session.hidden))
            .take(MOST.saturating_sub(self.staged.len()))
            .cloned()
            .collect::<Vec<_>>();
        self.waiting.retain(|id| list.get(id).is_none());
        Self::include_in_order(&mut self.staged, &restored, &self.saved_order);
        for id in &restored {
            if let Some(session) = list.get(id) {
                self.origins.insert(id.clone(), session.origin());
            }
        }
        restored
    }

    fn depart(&mut self, id: &str, place: usize) {
        if self.selected.as_deref() == Some(id) {
            self.leave_unreads();
        }
        if self.closing.remove(id) {
            self.dismiss(id);
            return;
        }
        self.departures.push(Departure {
            id: id.to_owned(),
            place,
        });
        let extra = self.departures.len().saturating_sub(MOST_DEPARTURES);
        self.departures.drain(..extra);
        // One of this computer has ended. One of another computer may only start again there.
        if !self.local.contains(id)
            && let Some(selected) = self.selected.take_if(|selected| selected == id)
        {
            self.waiting_selected = Some(Selection {
                canvas_open: self.canvas.as_deref() == Some(id),
                id: selected,
            });
        }
        self.dismiss(id);
    }

    /// The session that stood in front stands there again as soon as it is there.
    fn select_after(&mut self) {
        if let Some(target) = self.waiting_selected.take() {
            if self.on_stage(&target.id) {
                if target.canvas_open {
                    self.show_canvas(&target.id);
                } else {
                    self.pick(&target.id);
                }
            } else if self.waiting.contains(&target.id)
                || self.departures.iter().any(|d| d.id == target.id)
            {
                self.waiting_selected = Some(target);
            }
        }
        if self.selected.is_none() && self.waiting_selected.is_none() {
            let shown = self.focused.as_ref().or(self.staged.first());
            self.select(shown.cloned());
        }
        if self.single() && self.focused.is_none() {
            self.stand_one_alone();
        }
    }

    fn include_in_order(staged: &mut Vec<String>, pending: &[String], order: &[String]) {
        if pending.is_empty() {
            return;
        }
        let ranks: BTreeMap<_, _> = order.iter().enumerate().map(|(i, id)| (id, i)).collect();
        for id in pending {
            if staged.contains(id) {
                continue;
            }
            let rank = ranks.get(id);
            let place = staged
                .iter()
                .position(|other| ranks.get(other) > rank)
                .unwrap_or(staged.len());
            staged.insert(place, id.clone());
        }
    }

    pub(super) fn saved(&self) -> Saved {
        let mut sessions = self.staged.clone();
        Self::include_in_order(&mut sessions, &self.waiting, &self.saved_order);
        let mut selected = self.canvas.as_ref().or(self.selected.as_ref());
        let mut canvas_open = self.canvas.is_some();
        if let Some(target) = &self.waiting_selected {
            if let Some(departure) = self.departures.iter().find(|d| d.id == target.id) {
                sessions.insert(departure.place.min(sessions.len()), target.id.clone());
            }
            if sessions.contains(&target.id) {
                selected = Some(&target.id);
                canvas_open = target.canvas_open;
            }
        }
        sessions.truncate(MOST_SAVED_SESSIONS);
        let pins = self.pins[self.pins.len().saturating_sub(MOST_SAVED_PINS)..].to_vec();
        let origins = sessions
            .iter()
            .chain(&pins)
            .filter_map(|id| {
                let origin = self.origins.get(id)?;
                origin.identity()?;
                Some((id.clone(), origin.clone()))
            })
            .collect();
        Saved {
            origins,
            terminals: sessions,
            selected: selected.cloned(),
            canvas_open,
            pins,
        }
    }
}
