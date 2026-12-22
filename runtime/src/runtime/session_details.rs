use std::collections::{BTreeSet, HashMap};

use serde_json::Value;
use tokio::time::{Duration, Instant};
use uuid::Uuid;

use super::{MAX_SESSIONS, Runtime, asking::Question};
use crate::{Command, Error, EventBody, Result, protocol::SessionDetail};

const GAP: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_mins(5);

/// What the person's other computers tell about their sessions.
#[derive(Default)]
pub(super) struct Details {
    pub(super) watches: HashMap<String, Watch>,
    shown: bool,
}

#[derive(Default)]
pub(super) struct Watch {
    question: Question,
    version: Option<u64>,
}

impl Runtime {
    pub(super) fn watch_details(&mut self) {
        let on_screen = self.on_screen();
        if on_screen && !self.details.shown {
            for watch in self.details.watches.values_mut() {
                watch.question = Question::default();
            }
        }
        self.details.shown = on_screen;
        if !on_screen {
            return;
        }
        let Some(computers) = self.detailed_computers() else {
            return;
        };
        self.details
            .watches
            .retain(|device, _| computers.contains(device));
        self.ask_details(computers, true);
    }

    pub(super) fn refresh_details(&mut self) {
        if !self.on_screen()
            && let Some(computers) = self.detailed_computers()
        {
            self.ask_details(computers, false);
        }
    }

    pub(super) fn details_due(&self) -> Option<Instant> {
        let now = Instant::now();
        self.details
            .shown
            .then(|| {
                self.details
                    .watches
                    .values()
                    .filter_map(|watch| watch.question.due())
                    .filter(|next| *next > now)
                    .min()
            })
            .flatten()
    }

    pub(super) fn on_screen(&self) -> bool {
        !self.network.inner.link.in_background()
            && self
                .visible
                .values()
                .any(|shown| shown.on_screen && !shown.lifetime.is_cancelled())
    }

    fn detailed_computers(&self) -> Option<BTreeSet<String>> {
        let identity = self
            .network
            .identity()
            .filter(|identity| identity.enrolled)?;
        Some(
            self.remotes
                .iter()
                .filter(|(id, entry)| {
                    entry.is_owner && self.host_online(**id) && !self.streams(**id)
                })
                .filter_map(|(_, entry)| entry.host_device_id.clone())
                .filter(|host| *host != identity.device_id)
                .collect(),
        )
    }

    /// Asks for all that changed. `hold` lets a computer wait with its answer until it has news.
    fn ask_details(&mut self, computers: BTreeSet<String>, hold: bool) {
        for device in computers {
            let watch = self.details.watches.entry(device.clone()).or_default();
            let command = Command::ListSessionDetails {
                request_id: Uuid::now_v7().to_string(),
                after: watch.version.filter(|_| hold),
            };
            self.ask(
                |runtime, device| Some(&mut runtime.details.watches.get_mut(device)?.question),
                &device,
                &command,
                Self::details_answered,
            );
        }
    }

    pub(super) fn details_answered(&mut self, device: &str, answer: Result<Value>) {
        let Some(watch) = self.details.watches.get_mut(device) else {
            return;
        };
        match answer.and_then(details_of) {
            Ok((version, details)) => {
                watch.version = Some(version);
                watch.question.answered(GAP);
                if let Some(details) = details {
                    self.learn_details(device, details);
                }
            }
            Err(error) => {
                watch.question.failed(FIRST_RETRY, LAST_RETRY);
                tracing::debug!(%error, "another computer did not tell about its sessions");
            }
        }
    }

    fn learn_details(&mut self, device: &str, details: Vec<SessionDetail>) {
        let mut told = details
            .into_iter()
            .filter_map(|detail| Some((Uuid::parse_str(&detail.session_id).ok()?, detail)))
            .collect::<HashMap<_, _>>();
        let ids = self
            .remotes
            .iter()
            .filter(|(id, entry)| {
                entry.is_owner
                    && entry.host_device_id.as_deref() == Some(device)
                    && !self.streams(**id)
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        let mut changed = false;
        for id in ids {
            let detail = told.remove(&id);
            let viewed = self.remote(id).is_some();
            let shared = self
                .listed
                .get(&id)
                .filter(|listed| listed.online)
                .map(|listed| (listed.incarnation_id.to_string(), listed.status.clone()));
            let Some(entry) = self.remotes.get_mut(&id) else {
                continue;
            };
            if let Some(detail) = detail.as_ref() {
                if let Some(folder) = detail.working_dir.clone()
                    && entry.working_dir.as_ref() != Some(&folder)
                {
                    entry.working_dir = Some(folder);
                    changed = true;
                }
                if entry.repository_dir != detail.repository_dir {
                    entry.repository_dir.clone_from(&detail.repository_dir);
                    changed = true;
                }
            }
            if viewed {
                continue;
            }
            let (title, program) =
                detail.map_or((None, None), |detail| (detail.summary, detail.program));
            if entry.title != title || entry.title_program != program {
                entry.title = title;
                entry.title_program = program;
                let status = shared
                    .filter(|(incarnation, _)| *incarnation == entry.incarnation_id)
                    .and_then(|(_, status)| status);
                super::entry::forget_stale_title(entry, status.as_ref());
                changed = true;
            }
        }
        if changed {
            self.publish_catalog();
        }
    }
}

fn details_of(answer: Value) -> Result<(u64, Option<Vec<SessionDetail>>)> {
    match EventBody::new(answer) {
        Ok(EventBody::SessionResult {
            details_version: Some(version),
            details,
            ..
        }) if details.as_ref().is_none_or(|details| {
            details.len() <= MAX_SESSIONS && details.iter().all(SessionDetail::is_valid)
        }) =>
        {
            Ok((version, details))
        }
        Ok(EventBody::SessionError { message, .. }) => Err(Error::Text(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
