//! What the person's other computers tell about their sessions besides the list.

use std::collections::{BTreeSet, HashMap};

use tokio::time::{Duration, Instant};
use uuid::Uuid;

use crate::runtime::{MAX_SESSIONS, Runtime, asking::Question};
use crate::{
    Command, Error, Result,
    ids::parse_id,
    network::RemoteSession,
    protocol::{Reply, SessionDetail},
};

const GAP: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_mins(5);

/// What the person's other computers tell about their sessions.
#[derive(Default)]
pub(in crate::runtime) struct Details {
    watches: HashMap<String, Watch>,
    /// The list is on screen, and the server named the sessions on the connection of now.
    watching: bool,
}

impl Details {
    /// Another account is signed in, and its computers are others.
    pub(in crate::runtime) fn forget_account(&mut self) {
        self.watches.clear();
    }

    /// Asks these computers at once: they or this device were away, and there can be news.
    fn ask_again(&mut self, computers: impl Fn(&String) -> bool) {
        for (device, watch) in &mut self.watches {
            if computers(device) {
                watch.question = Question::default();
            }
        }
    }

    /// What its computer told last about a session, or about the one that it goes on from.
    pub(super) fn told(&self, listed: &RemoteSession) -> Option<&SessionDetail> {
        let told = &self.watches.get(&listed.host_device_id)?.told;
        let before = || told.get(&listed.restored_from?);
        told.get(&listed.id).or_else(before)
    }
}

#[derive(Default)]
struct Watch {
    question: Question,
    version: Option<u64>,
    /// What it told stays while it is away, and as long as the server lists the session. The server
    /// can also list a session after its computer told about it.
    told: HashMap<Uuid, SessionDetail>,
}

impl Runtime {
    pub(in crate::runtime) fn watch_details(&mut self) {
        let connection = self.network.link().connection();
        let watching = self.on_screen() && self.remotes.is_listed_on(connection);
        if watching && !self.details.watching {
            self.details.ask_again(|_| true);
        }
        self.details.watching = watching;
        if !watching {
            return;
        }
        let Some(computers) = self.detailed_computers() else {
            return;
        };
        self.details.ask_again(|device| !computers.contains(device));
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
            .watching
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
                .filter(|listed| self.owns(listed) && listed.online)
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
                    let with_id =
                        |detail: SessionDetail| Some((parse_id(&detail.session_id).ok()?, detail));
                    let remotes = &self.remotes;
                    watch.told.retain(|id, _| remotes.has(*id));
                    watch.told.extend(details.into_iter().filter_map(with_id));
                    self.publish_catalog();
                }
            }
            Err(error) => {
                watch.question.failed(FIRST_RETRY, LAST_RETRY);
                tracing::debug!(%error, "another computer did not tell about its sessions");
            }
        }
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
        _ => Err(Error::Text(crate::error::other_version())),
    }
}
