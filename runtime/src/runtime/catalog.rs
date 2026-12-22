use std::time::Duration;

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    Runtime,
    entry::{calls, reachable, reads_title, reported_by_host, show_program},
};
use crate::{
    Event,
    protocol::{EventBody, SessionEntry, SessionStatus},
    terminal::SessionView,
};

pub(super) const PACE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(super) struct Catalog {
    sent: Option<(Instant, Listing)>,
    waiting: Option<(Instant, Listing)>,
    asked: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Listing {
    pub(super) user: Option<String>,
    pub(super) epoch: u64,
    pub(super) sessions: Vec<SessionEntry>,
}

impl Catalog {
    pub(super) fn ask(&mut self) {
        self.asked = true;
    }

    pub(super) fn changed(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if !self.asked
            && let Some((at, sent)) = &self.sent
            && now < *at + PACE
            && !listing.awaited(sent)
        {
            self.waiting = Some((*at + PACE, listing));
            return None;
        }
        self.waiting = None;
        self.send(listing, now)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.waiting.as_ref().map(|(due, _)| *due)
    }

    pub(super) fn take_due(&mut self, now: Instant) -> Option<Event> {
        self.due()
            .is_some_and(|due| due <= now)
            .then(|| self.take(now))
            .flatten()
    }

    pub(super) fn take(&mut self, now: Instant) -> Option<Event> {
        let (_, listing) = self.waiting.take()?;
        self.send(listing, now)
    }

    fn send(&mut self, listing: Listing, now: Instant) -> Option<Event> {
        if !self.asked && self.sent.as_ref().is_some_and(|(_, sent)| sent == &listing) {
            return None;
        }
        self.asked = false;
        self.sent = Some((now, listing.clone()));
        Some(listing.event())
    }
}

impl Listing {
    fn awaited(&self, sent: &Self) -> bool {
        self.sessions.len() != sent.sessions.len()
            || self
                .sessions
                .iter()
                .zip(&sent.sessions)
                .any(|(entry, before)| {
                    entry.id != before.id
                        || entry.incarnation_id != before.incarnation_id
                        || (entry.status == SessionStatus::Closing
                            && before.status != SessionStatus::Closing)
                        || entry.shown_face != before.shown_face
                        || SessionView::new(entry.face, entry.canvas.as_ref())
                            != SessionView::new(before.face, before.canvas.as_ref())
                })
    }

    pub(super) fn event(self) -> Event {
        Event {
            account_user_id: self.user,
            account_epoch: self.epoch,
            event: EventBody::SessionsSnapshot {
                sessions: self.sessions,
            },
            recipient: None,
        }
    }
}

impl Runtime {
    pub(super) fn catalog(&self) -> std::sync::MutexGuard<'_, Catalog> {
        self.catalog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn session_entries(&self) -> impl Iterator<Item = &SessionEntry> {
        let entries = self.remotes.values().filter(|entry| !entry.dosi);
        #[cfg(feature = "host")]
        let entries = entries.chain(self.local.values().map(|local| &local.entry));
        entries
    }

    pub(super) fn entries(&self) -> Vec<SessionEntry> {
        let mut entries: Vec<_> = self.session_entries().cloned().collect();
        entries.sort_by(|left, right| left.id.cmp(&right.id));
        self.order.sort(self.scope.user.as_deref(), &mut entries);
        for entry in &mut entries {
            show_program(entry);
            if !self.input_notices.is_empty()
                && entry.message.is_none()
                && let Ok(id) = Uuid::parse_str(&entry.id)
                && let Some(notice) = self.input_notices.get(&id)
            {
                entry.message = Some(notice.text());
            }
        }
        entries
    }

    pub(super) fn publish_catalog(&mut self) {
        #[cfg(feature = "host")]
        {
            self.check_meeting_target();
            self.prune_mentions();
        }
        let mut entries = self.entries();
        let watched = self.watched();
        let now = tokio::time::Instant::now();
        for entry in &entries {
            let id = &entry.id;
            let looked = watched.contains(id);
            let spinning = if entry.program_status.is_some() {
                Some(false)
            } else {
                reads_title(entry).then_some(entry.working)
            };
            if self.attention.spinner_stopped(id, spinning) && calls(entry) && !looked {
                self.attention.mark_here(id);
            }
            if !reported_by_host(entry) && reachable(entry) {
                self.attention
                    .observe(id, entry.waiting, calls(entry), looked, now);
            }
        }
        self.attention
            .retain(&entries.iter().map(|entry| entry.id.as_str()).collect());
        self.faces.follow(self.scope.user.as_deref(), &entries);
        self.drafts.follow(self.scope.user.as_deref(), &entries);
        if self.order.follow(self.scope.user.as_deref(), &entries) {
            self.order.sort(self.scope.user.as_deref(), &mut entries);
        }
        #[cfg(feature = "host")]
        for local in self.local.values() {
            local.tell_canvas_who_shares();
        }
        #[cfg(feature = "host")]
        self.share_marks();
        #[cfg(feature = "host")]
        self.follow_agents(&entries);
        #[cfg(feature = "host")]
        self.sessions_changed_for_restart();
        #[cfg(feature = "host")]
        self.tell_peers(&entries);
        #[cfg(feature = "host")]
        self.note_details(&self.session_details());
        let listing = self.listing(entries);
        self.send_list(|catalog, now| catalog.changed(listing, now));
        self.tell_dosi_canvases();
        self.call_started();
    }

    pub(super) fn publish_asked_catalog(&mut self) {
        self.catalog().ask();
        self.dosi_canvases_told = None;
        self.publish_catalog();
    }

    pub(super) fn listing(&self, mut sessions: Vec<SessionEntry>) -> Listing {
        for entry in &mut sessions {
            entry.attention = self.attention.signed(&entry.id);
            entry.unread = self.unread.contains(&entry.id);
            self.faces.present(self.scope.user.as_deref(), entry);
        }
        Listing {
            user: self.scope.user.clone(),
            epoch: self.scope.epoch,
            sessions,
        }
    }
}
