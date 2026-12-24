//! Which sessions wait for the person, and when that is over.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    time::Duration,
};

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    EventBody,
    network::{Elsewhere, Marked, TerminalControl, TerminalStatus},
    protocol::{Cue, Presence},
    terminal::{RemoteTerminal, Waiting},
};

#[cfg(feature = "host")]
mod here;

const SETTLE: Duration = Duration::from_secs(2);
const QUIET_AFTER_SOUND: Duration = Duration::from_secs(30);
const SEEN_AGAIN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(in crate::runtime) struct Attention {
    kept: HashMap<String, Kept>,
    reported: HashMap<String, Reported>,
    local: HashSet<String>,
    spinning: HashMap<String, bool>,
    started: Vec<(String, Waiting)>,
    clients: HashMap<Uuid, Client>,
    presence: Presence,
    elsewhere: Elsewhere,
    present: bool,
    sounded: Option<Instant>,
}

struct Kept {
    wait: Option<Waiting>,
    since: Instant,
    look: Look,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Quiet,
    Settling,
    Seen,
    Marked { called: bool },
}

impl Kept {
    const fn marked(&self) -> bool {
        matches!(self.look, Look::Marked { .. })
    }

    fn end_by_look(&mut self) -> bool {
        matches!(
            std::mem::replace(&mut self.look, Look::Seen),
            Look::Marked { .. }
        )
    }
}

struct Reported {
    wait: Option<Waiting>,
    marked: bool,
    told: Option<Instant>,
    called: bool,
}

struct Client {
    presence: Presence,
    lifetime: CancellationToken,
}

impl Attention {
    pub(in crate::runtime) fn marked(&self, id: &str) -> bool {
        self.kept.get(id).is_some_and(Kept::marked) || self.reported_marked(id)
    }

    pub(in crate::runtime) fn signed(&self, id: &str) -> bool {
        self.marked(id) || self.local.contains(id)
    }

    pub(in crate::runtime) fn observe(
        &mut self,
        id: &str,
        wait: Option<Waiting>,
        calls: bool,
        watched: bool,
        now: Instant,
    ) {
        match self.kept.get_mut(id) {
            Some(kept) if kept.wait == wait => {}
            Some(kept) => {
                let look = if wait.is_none() || !calls {
                    Look::Quiet
                } else if watched {
                    Look::Seen
                } else {
                    Look::Settling
                };
                *kept = Kept {
                    wait,
                    since: now,
                    look,
                };
            }
            None => {
                self.kept.insert(
                    id.to_owned(),
                    Kept {
                        wait,
                        since: now,
                        look: Look::Quiet,
                    },
                );
            }
        }
    }

    pub(in crate::runtime) fn settle(&mut self, now: Instant, watched: &BTreeSet<String>) -> bool {
        let mut started = false;
        for (id, kept) in &mut self.kept {
            let Some(wait) = kept.wait.filter(|_| kept.look == Look::Settling) else {
                continue;
            };
            if now.saturating_duration_since(kept.since) < SETTLE {
                continue;
            }
            if watched.contains(id) {
                kept.look = Look::Seen;
            } else {
                kept.look = Look::Marked { called: false };
                self.started.push((id.clone(), wait));
                started = true;
            }
        }
        started
    }

    pub(in crate::runtime) fn look(&mut self, watched: &BTreeSet<String>) -> bool {
        let mut ended = false;
        for id in watched {
            ended |= self.look_at(id);
        }
        ended
    }

    pub(in crate::runtime) fn look_at(&mut self, id: &str) -> bool {
        let kept = self.kept.get_mut(id).is_some_and(Kept::end_by_look);
        self.local.remove(id) || kept
    }

    pub(in crate::runtime) fn reported_marked(&self, id: &str) -> bool {
        self.reported
            .get(id)
            .is_some_and(|reported| reported.marked)
    }

    pub(in crate::runtime) fn mark_here(&mut self, id: &str) {
        self.local.insert(id.to_owned());
    }

    pub(in crate::runtime) fn spinner_stopped(&mut self, id: &str, spinning: Option<bool>) -> bool {
        let Some(spinning) = spinning else {
            return false;
        };
        let before = self.spinning.insert(id.to_owned(), spinning);
        before == Some(true) && !spinning
    }

    pub(in crate::runtime) fn report(
        &mut self,
        id: &str,
        status: Option<&TerminalStatus>,
        live: bool,
    ) {
        let wait = status.and_then(TerminalStatus::waiting);
        let marked = wait.is_some() && status.is_some_and(|status| status.attention);
        let before = self
            .reported
            .get(id)
            .filter(|before| marked && before.marked && before.wait == wait);
        let (told, called) = before.map_or((None, false), |before| (before.told, before.called));
        if let Some(wait) = wait.filter(|_| marked && before.is_none() && live) {
            self.started.push((id.to_owned(), wait));
        }
        self.reported.insert(
            id.to_owned(),
            Reported {
                wait,
                marked,
                told,
                called,
            },
        );
    }

    pub(in crate::runtime) fn to_tell(
        &self,
        watched: &BTreeSet<String>,
        now: Instant,
    ) -> Vec<String> {
        watched
            .iter()
            .filter(|id| {
                self.reported.get(*id).is_some_and(|reported| {
                    reported.marked
                        && reported
                            .told
                            .is_none_or(|at| now.saturating_duration_since(at) >= SEEN_AGAIN)
                })
            })
            .cloned()
            .collect()
    }

    pub(in crate::runtime) fn told(&mut self, id: &str, now: Instant) {
        if let Some(reported) = self.reported.get_mut(id) {
            reported.told = Some(now);
        }
    }

    pub(in crate::runtime) fn due(
        &self,
        watched: &BTreeSet<String>,
        can_tell: impl Fn(&str) -> bool,
    ) -> Option<Instant> {
        let settles = self
            .kept
            .values()
            .filter(|kept| kept.wait.is_some() && kept.look == Look::Settling)
            .map(|kept| kept.since + SETTLE);
        let told_again = watched
            .iter()
            .filter(|id| can_tell(id))
            .filter_map(|id| self.reported.get(id))
            .filter(|reported| reported.marked)
            .filter_map(|reported| reported.told)
            .map(|told| told + SEEN_AGAIN);
        settles.chain(told_again).min()
    }

    pub(in crate::runtime) fn retain(&mut self, ids: &HashSet<&str>) {
        self.kept.retain(|id, _| ids.contains(id.as_str()));
        self.reported.retain(|id, _| ids.contains(id.as_str()));
        self.local.retain(|id| ids.contains(id.as_str()));
        self.spinning.retain(|id, _| ids.contains(id.as_str()));
    }

    pub(in crate::runtime) fn take_started(&mut self) -> Vec<(String, Waiting)> {
        std::mem::take(&mut self.started)
    }

    pub(in crate::runtime) fn present(
        &mut self,
        client: Uuid,
        presence: Presence,
        lifetime: CancellationToken,
    ) {
        self.clients.insert(client, Client { presence, lifetime });
    }

    pub(in crate::runtime) fn looks(&self, client: &Uuid) -> bool {
        self.clients
            .get(client)
            .is_none_or(|client| client.presence == Presence::Kodosi)
    }

    fn device(&self) -> Presence {
        self.clients
            .values()
            .filter(|client| !client.lifetime.is_cancelled())
            .map(|client| client.presence)
            .max()
            .unwrap_or_default()
    }

    pub(in crate::runtime) fn changed_presence(&mut self) -> Option<Presence> {
        self.clients
            .retain(|_, client| !client.lifetime.is_cancelled());
        let presence = self.device();
        (std::mem::replace(&mut self.presence, presence) != presence).then_some(presence)
    }

    fn person_present(&self) -> bool {
        matches!(self.device(), Presence::Kodosi | Presence::Here)
            || self.elsewhere.kodosi
            || self.elsewhere.here
    }

    pub(in crate::runtime) fn person_changed(&mut self) -> Option<bool> {
        let present = self.person_present();
        (std::mem::replace(&mut self.present, present) != present).then_some(present)
    }

    pub(in crate::runtime) fn hear_elsewhere(&mut self, elsewhere: Elsewhere) {
        self.elsewhere = elsewhere;
    }

    pub(in crate::runtime) fn lose_elsewhere(&mut self) {
        self.elsewhere = Elsewhere::default();
        self.present = self.person_present();
    }

    pub(in crate::runtime) fn forget_account(&mut self) {
        self.lose_elsewhere();
    }

    pub(in crate::runtime) fn call_waits(&mut self, now: Instant) -> Vec<(String, Cue)> {
        let Some(can_be_here) = self.shows() else {
            return Vec::new();
        };
        let blocked = Some(Waiting::Blocked);
        let mut waits = Vec::new();
        for (id, kept) in &mut self.kept {
            if kept.wait == blocked && kept.look == (Look::Marked { called: false }) {
                kept.look = Look::Marked { called: true };
                waits.push(id.clone());
            }
        }
        for (id, reported) in &mut self.reported {
            if reported.wait == blocked && reported.marked && !reported.called {
                reported.called = true;
                waits.push(id.clone());
            }
        }
        waits
            .into_iter()
            .map(|id| (id, self.cue(can_be_here, true, now)))
            .collect()
    }

    fn shows(&self) -> Option<bool> {
        let nobody_elsewhere = !self.elsewhere.kodosi && !self.elsewhere.here;
        match self.device() {
            Presence::Here if !self.elsewhere.kodosi => Some(true),
            Presence::Idle if nobody_elsewhere => Some(true),
            Presence::Away if nobody_elsewhere => Some(false),
            _ => None,
        }
    }

    pub(in crate::runtime) fn call(
        &mut self,
        id: &str,
        wait: Waiting,
        now: Instant,
    ) -> Option<Cue> {
        if !self.marked(id) {
            return None;
        }
        let can_be_here = self.shows()?;
        if let Some(kept) = self.kept.get_mut(id).filter(|kept| kept.marked()) {
            kept.look = Look::Marked { called: true };
        }
        if let Some(reported) = self.reported.get_mut(id) {
            reported.called = true;
        }
        Some(self.cue(can_be_here, wait == Waiting::Blocked, now))
    }

    fn cue(&mut self, can_be_here: bool, sounds: bool, now: Instant) -> Cue {
        if !can_be_here {
            return Cue::List;
        }
        let quiet = self
            .sounded
            .is_some_and(|at| now.saturating_duration_since(at) < QUIET_AFTER_SOUND);
        if !sounds || quiet {
            return Cue::Banner;
        }
        self.sounded = Some(now);
        Cue::Sound
    }
}

pub(in crate::runtime) struct Shown {
    pub(in crate::runtime) lifetime: CancellationToken,
    pub(in crate::runtime) ids: BTreeSet<String>,
    pub(in crate::runtime) dosi: bool,
    pub(in crate::runtime) project: Option<String>,
    pub(in crate::runtime) watching: bool,
    pub(in crate::runtime) on_screen: bool,
}

impl Runtime {
    pub(in crate::runtime) fn call_started(&mut self) {
        let now = tokio::time::Instant::now();
        for (id, wait) in self.attention.take_started() {
            self.waits_here(&id, wait);
            if let Some(cue) = self.attention.call(&id, wait, now) {
                self.emit(EventBody::TerminalAttention {
                    session_id: id,
                    cue,
                });
            }
        }
    }

    pub(in crate::runtime) fn person_changed(&mut self) {
        let Some(present) = self.attention.person_changed() else {
            return;
        };
        if present {
            self.postpone_restart();
            return;
        }
        let now = tokio::time::Instant::now();
        for (id, cue) in self.attention.call_waits(now) {
            self.emit(EventBody::TerminalAttention {
                session_id: id,
                cue,
            });
        }
    }

    /// What the person has before them.
    fn looked_at(&self) -> impl Iterator<Item = &Shown> {
        self.views
            .shown()
            .filter(|(client, shown)| shown.watching && self.attention.looks(client))
            .map(|(_, shown)| shown)
    }

    pub(in crate::runtime) fn watched(&self) -> BTreeSet<String> {
        self.looked_at()
            .flat_map(|shown| shown.ids.iter().cloned())
            .collect()
    }

    pub(in crate::runtime) fn looked_projects(&self) -> BTreeSet<String> {
        self.looked_at()
            .filter_map(|shown| shown.project.clone())
            .collect()
    }

    pub(in crate::runtime) fn looks_at_dosi(&self) -> bool {
        self.looked_at().any(|shown| shown.dosi)
    }

    pub(in crate::runtime) fn attend(&mut self) {
        if let Some(presence) = self.attention.changed_presence() {
            self.network.link().present(presence);
        }
        self.person_changed();
        let watched = self.watched();
        let now = tokio::time::Instant::now();
        let ended = self.attention.look(&watched);
        if self.attention.settle(now, &watched) || ended {
            self.publish_catalog();
        }
        self.tell_seen(&watched, now);
        for id in self.unread.look(&watched, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(crate::network::Marked::Session(id));
            }
        }
        self.see_projects(now);
    }

    pub(in crate::runtime) fn take_back_mark(&mut self, marked: crate::network::Marked) {
        let network = self.network.clone();
        self.spawn_for_person(
            async move { network.mark(marked, false).await },
            move |runtime, result| match (result, marked) {
                (Ok(()), Marked::Session(id)) => {
                    if runtime.unread.taken_back(&id.to_string()) {
                        runtime.publish_catalog();
                    }
                }
                (Ok(()), Marked::Project(id)) => {
                    if runtime.projects.marks.taken_back(&id.to_string()) {
                        runtime.tell_project_news();
                    }
                }
                (Err(error), marked) => {
                    tracing::debug!(%error, ?marked, "an unread mark stays until its next take-back");
                }
            },
        );
    }

    fn tell_seen(&mut self, watched: &BTreeSet<String>, now: tokio::time::Instant) {
        for id in self.attention.to_tell(watched, now) {
            let Some(connection) = self.streaming(&id) else {
                continue;
            };
            let seen = connection.tell(TerminalControl::Seen);
            tokio::spawn(async move {
                if let Err(error) = seen.await {
                    tracing::debug!(%error, "a terminal did not hear that its person saw it");
                }
            });
            self.attention.told(&id, now);
        }
    }

    pub(in crate::runtime) fn streaming(&self, id: &str) -> Option<&RemoteTerminal> {
        self.views.get(Uuid::parse_str(id).ok()?)?.streaming()
    }
}
