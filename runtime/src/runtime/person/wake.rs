//! How the person's other computers wake: what each has said of itself, which of them are online, and what this
//! device has read of its own network. `list` makes the list that the apps draw, `attempt` wakes a computer or
//! tests it.

pub(in crate::runtime) mod attempt;
pub(in crate::runtime) mod list;

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{sync::watch, time::Instant};
use uuid::Uuid;

use super::wake::attempt::{Attempt, FailedWake};
use crate::{
    Command, Error, Result,
    check::Checked as _,
    protocol::{ComputerPower, KeepAwake, Reply, WakeDetails, WakeTest},
    runtime::{MAX_JOBS, Runtime, asking::Question},
    saver::Saver,
    wake::{self, Hosts, OwnNetwork},
};

const REFRESH: Duration = Duration::from_mins(10);
const RETRY: Duration = Duration::from_mins(2);

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Known {
    details: WakeDetails,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unreported: Option<WakeTest>,
}

impl Known {
    fn needs_public_address(&self) -> bool {
        self.details.public.is_some() && self.details.links.iter().any(|link| link.router.is_none())
    }
}

pub(in crate::runtime) struct Wakes {
    accounts: BTreeMap<String, BTreeMap<String, Known>>,
    saver: Saver,
    asks: HashMap<String, Question>,
    hosts: watch::Sender<Hosts>,
    busy: HashMap<String, Attempt>,
    failed: HashMap<String, FailedWake>,
    own: OwnNetwork,
    own_read: Option<u64>,
    reading_own: Option<Uuid>,
    refresh_own: Option<Instant>,
    told: Option<(Option<KeepAwake>, Vec<ComputerPower>)>,
}

impl Wakes {
    pub(in crate::runtime) fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("wake.json"),
            "how the computers wake",
        );
        Self {
            accounts,
            saver,
            asks: HashMap::new(),
            hosts: watch::Sender::new(Hosts::default()),
            busy: HashMap::new(),
            failed: HashMap::new(),
            own: OwnNetwork::default(),
            own_read: None,
            reading_own: None,
            refresh_own: None,
            told: None,
        }
    }

    fn save(&self) {
        self.saver.save_json(&self.accounts);
    }

    pub(in crate::runtime) async fn saved(&self) {
        self.saver.saved().await;
    }

    pub(in crate::runtime) fn network_changed(&mut self) {
        self.own_read = None;
        self.reading_own = None;
        self.refresh_own = None;
    }

    pub(in crate::runtime) fn forget_account(&mut self) {
        self.asks.clear();
        self.network_changed();
        self.hosts.send_replace(Hosts::default());
        self.busy.clear();
        self.failed.clear();
        self.told = None;
    }

    pub(super) fn is_online(&self, device: &str) -> bool {
        self.hosts.borrow().online.contains(device)
    }

    /// The computers of this account that are online, as the server said last.
    pub(in crate::runtime) fn hosts(&self) -> watch::Ref<'_, Hosts> {
        self.hosts.borrow()
    }

    /// How this computer wakes, once it has read its own network.
    #[cfg(feature = "host")]
    pub(in crate::runtime) fn own_details(
        &self,
        keep_awake: KeepAwake,
        tested: Option<WakeTest>,
    ) -> Option<WakeDetails> {
        self.own_read?;
        Some(self.own.details(keep_awake, tested))
    }
}

fn details_of(reply: Option<Reply>) -> Result<WakeDetails> {
    let Some(Reply::Wakes { wake } | Reply::WakesNow { wake }) = reply else {
        return Err(Error::Text(crate::error::other_version()));
    };
    wake.check()?;
    Ok(wake)
}

impl Runtime {
    pub(in crate::runtime) fn hosts_heard(&mut self, online: Option<Vec<String>>) {
        let hosts = Hosts {
            heard: online.is_some(),
            online: online.unwrap_or_default().into_iter().collect(),
        };
        let before = self.wakes.hosts.send_replace(hosts);
        self.desktop_computers();
        for device in before
            .online
            .symmetric_difference(&self.wakes.hosts.borrow().online)
        {
            self.wakes.asks.remove(device);
            self.wakes.failed.remove(device);
        }
        self.ask_wakes();
        self.publish_power();
    }

    pub(in crate::runtime) fn devices_listed(&mut self) {
        self.desktop_computers();
        let labels = self.lists.device_names();
        let trusted = self.network.identity().is_some_and(|own| own.enrolled);
        // Only a trusted device sees the whole list, and it stands in it itself.
        if trusted && !labels.is_empty() {
            let wakes = &mut self.wakes;
            wakes.asks.retain(|device, _| labels.contains_key(device));
            wakes.busy.retain(|device, _| labels.contains_key(device));
            wakes.failed.retain(|device, _| labels.contains_key(device));
            if let Some(user) = &self.scope.user
                && let Some(known) = self.wakes.accounts.get_mut(user)
                && known.keys().any(|device| !labels.contains_key(device))
            {
                known.retain(|device, _| labels.contains_key(device));
                self.wakes.save();
            }
        }
        self.ask_wakes();
        self.publish_power();
    }

    pub(in crate::runtime) fn ask_wakes(&mut self) {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return;
        };
        self.read_own();
        let online = self.wakes.hosts.borrow().online.clone();
        if online.is_empty() {
            return;
        }
        let labels = self.lists.device_names();
        for device in online {
            if !labels.contains_key(&device) || device == identity.device_id {
                continue;
            }
            self.wakes.asks.entry(device.clone()).or_default();
            let request_id = Uuid::now_v7().to_string();
            let known = self.known(&device);
            let unreported = known.and_then(|known| known.unreported.clone());
            let command = match unreported.clone() {
                Some(WakeTest { hardware, woke }) => Command::RecordWakeTest {
                    request_id,
                    hardware,
                    woke,
                },
                None => Command::DescribeWake { request_id },
            };
            self.ask(
                |runtime, device| runtime.wakes.asks.get_mut(device),
                &device,
                &command,
                move |runtime, device, answer| {
                    let details = answer.and_then(details_of);
                    runtime.wake_described(device, unreported.as_ref(), details);
                },
            );
        }
    }

    fn wake_described(
        &mut self,
        device: &str,
        reported: Option<&WakeTest>,
        result: Result<WakeDetails>,
    ) {
        let (Some(user), Some(question)) =
            (self.scope.user.clone(), self.wakes.asks.get_mut(device))
        else {
            return;
        };
        match result {
            Ok(details) => {
                question.answered(REFRESH);
                let known = self.wakes.accounts.entry(user).or_default();
                let unreported = known
                    .get(device)
                    .and_then(|known| known.unreported.clone())
                    .filter(|unreported| Some(unreported) != reported);
                let fresh = Known {
                    details,
                    unreported,
                };
                if known.get(device) != Some(&fresh) {
                    let first_missing_router = fresh.needs_public_address()
                        && !known.values().any(Known::needs_public_address);
                    known.insert(device.to_owned(), fresh);
                    if first_missing_router {
                        self.wakes.network_changed();
                        self.read_own();
                    }
                    self.wakes.save();
                    self.publish_power();
                }
            }
            Err(error) => {
                question.failed(RETRY, RETRY);
                tracing::debug!(%error, "a computer did not say how it wakes");
                if let Error::Refused(reason) = error
                    && let Some(reported) = reported.filter(|reported| reported.woke)
                    && let Some(known) = self.known_mut(device)
                    && known.unreported.as_ref() == Some(reported)
                {
                    known.unreported = None;
                    let failed = FailedWake::text(reason);
                    self.wakes.failed.insert(device.to_owned(), failed);
                    self.wakes.save();
                    self.publish_power();
                }
            }
        }
    }

    pub(in crate::runtime) fn kept_awake(&mut self, device: &str, keep_awake: KeepAwake) {
        let Some(known) = self.known_mut(device) else {
            return;
        };
        known.details.keep_awake = keep_awake;
        self.wakes.asks.remove(device);
        self.wakes.save();
        self.publish_power();
    }

    fn read_own(&mut self) {
        let connects = self.network.link().connects();
        if !self.online
            || self.wakes.reading_own.is_some()
            || (self.wakes.own_read == Some(connects)
                && self
                    .wakes
                    .refresh_own
                    .is_some_and(|next| next > Instant::now()))
            || self.jobs.len() >= MAX_JOBS
        {
            return;
        }
        let missing_router = self
            .known_computers()
            .is_some_and(|known| known.values().any(Known::needs_public_address));
        let number = Uuid::now_v7();
        self.wakes.reading_own = Some(number);
        let network = self.network.clone();
        let reading = async move {
            OwnNetwork::read(&network, |cards| {
                !cards.is_empty()
                    && (missing_router || cards.iter().any(|card| card.router.is_none()))
            })
            .await
        };
        self.spawn(reading, move |runtime, own, _| {
            runtime.own_network_read(own, connects, number);
        });
    }

    fn own_network_read(&mut self, own: OwnNetwork, connects: u64, number: Uuid) {
        if self.wakes.reading_own != Some(number) {
            return;
        }
        self.wakes.reading_own = None;
        if connects != self.network.link().connects() {
            self.read_own();
            return;
        }
        self.wakes.own_read = Some(connects);
        self.wakes.refresh_own = Some(Instant::now() + REFRESH);
        self.wakes.own = own;
        self.publish_power();
    }

    /// How the computers of this account wake.
    fn known_computers(&self) -> Option<&BTreeMap<String, Known>> {
        self.wakes.accounts.get(self.scope.user.as_ref()?)
    }

    fn known(&self, device: &str) -> Option<&Known> {
        self.known_computers()?.get(device)
    }

    fn known_mut(&mut self, device: &str) -> Option<&mut Known> {
        let known = self.wakes.accounts.get_mut(self.scope.user.as_ref()?)?;
        known.get_mut(device)
    }

    fn sender_for(&self, sleeper: &str, details: &WakeDetails) -> bool {
        if self.wakes.own.reaches(details) {
            return true;
        }
        let hosts = self.wakes.hosts.borrow();
        let Some(known) = self.known_computers() else {
            return false;
        };
        hosts
            .online
            .iter()
            .filter(|helper| *helper != sleeper)
            .filter_map(|helper| known.get(helper))
            .any(|helper| wake::helps(&helper.details, details))
    }

    fn wake_connected(&self) -> bool {
        let link = self.network.link();
        self.online
            && self.wakes.hosts.borrow().heard
            && link.down_since().is_none()
            && self.wakes.own_read == Some(link.connects())
    }
}
