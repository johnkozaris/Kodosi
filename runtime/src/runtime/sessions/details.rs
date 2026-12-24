//! What the person's other computers tell about their sessions besides the list.

use std::collections::{BTreeSet, HashMap};

use tokio::time::{Duration, Instant};
use uuid::Uuid;

use crate::runtime::{MAX_SESSIONS, Runtime, asking::Question};
use crate::{
    Command, Error, Result,
    protocol::{Reply, SessionDetail},
};

const GAP: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_mins(5);

/// What the person's other computers tell about their sessions.
#[derive(Default)]
pub(in crate::runtime) struct Details {
    watches: HashMap<String, Watch>,
    shown: bool,
}

impl Details {
    /// Another account is signed in, and its computers are others.
    pub(in crate::runtime) fn forget_account(&mut self) {
        self.watches.clear();
    }
}

#[derive(Default)]
pub(in crate::runtime) struct Watch {
    question: Question,
    version: Option<u64>,
}

impl Runtime {
    pub(in crate::runtime) fn watch_details(&mut self) {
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

    pub(in crate::runtime) fn refresh_details(&mut self) {
        if !self.on_screen()
            && let Some(computers) = self.detailed_computers()
        {
            self.ask_details(computers, false);
        }
    }

    pub(in crate::runtime) fn details_due(&self) -> Option<Instant> {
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

    pub(in crate::runtime) fn on_screen(&self) -> bool {
        !self.network.link().in_background() && self.views.shown().any(|(_, shown)| shown.on_screen)
    }

    fn detailed_computers(&self) -> Option<BTreeSet<String>> {
        let identity = self
            .network
            .identity()
            .filter(|identity| identity.enrolled)?;
        Some(
            self.remotes
                .all()
                .map(|remote| &remote.listed)
                .filter(|listed| {
                    self.owns(listed) && listed.online && !self.views.streams(listed.id)
                })
                .map(|listed| listed.host_device_id.clone())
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

    pub(in crate::runtime) fn details_answered(
        &mut self,
        device: &str,
        answer: Result<Option<Reply>>,
    ) {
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
            .all()
            .map(|remote| &remote.listed)
            .filter(|listed| {
                self.owns(listed)
                    && listed.host_device_id == device
                    && !self.views.streams(listed.id)
            })
            .map(|listed| listed.id)
            .collect::<Vec<_>>();
        for id in ids {
            let viewed = self.views.session(id).is_some();
            let detail = told.remove(&id);
            let Some(remote) = self.remotes.get_mut(id) else {
                continue;
            };
            let record = &mut remote.record;
            if let Some(detail) = &detail {
                if detail.working_dir.is_some() {
                    record.directory.clone_from(&detail.working_dir);
                }
                record.repository_dir.clone_from(&detail.repository_dir);
            }
            if !viewed {
                (record.title, record.program) =
                    detail.map_or((None, None), |detail| (detail.summary, detail.program));
            }
        }
        self.publish_catalog();
    }
}

fn details_of(reply: Option<Reply>) -> Result<(u64, Option<Vec<SessionDetail>>)> {
    match reply {
        Some(Reply::Details {
            details_version,
            details,
        }) if details.as_ref().is_none_or(|details| {
            details.len() <= MAX_SESSIONS && details.iter().all(SessionDetail::is_valid)
        }) =>
        {
            Ok((details_version, details))
        }
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
