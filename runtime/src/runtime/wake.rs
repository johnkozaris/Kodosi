use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::{MAX_JOBS, Runtime, asking::Question, saver::Saver};
use crate::{
    Command, Error, EventBody, Result,
    protocol::{
        Away, ComputerPower, ComputerSystem, KeepAwake, PowerBusy, WakeDetails, WakeProof,
        WakeTest, check::Checked as _,
    },
    text::Text,
    wake::{self, Hosts, OwnNetwork, Rouse, Roused, Tested, WakeAbility},
};

const REFRESH: Duration = Duration::from_mins(10);
const RETRY: Duration = Duration::from_mins(2);

#[derive(Clone, Serialize, Deserialize)]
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

struct FailedWake {
    message: Text,
    check_local_network: bool,
}

impl FailedWake {
    const fn text(message: Text) -> Self {
        Self {
            message,
            check_local_network: false,
        }
    }
}

struct Attempt {
    kind: PowerBusy,
    _cancel: DropGuard,
}

pub(super) struct Wakes {
    accounts: BTreeMap<String, BTreeMap<String, Known>>,
    saver: Saver,
    asks: HashMap<String, Question>,
    pub(super) hosts: watch::Sender<Hosts>,
    busy: HashMap<String, Attempt>,
    failed: HashMap<String, FailedWake>,
    pub(super) own: OwnNetwork,
    pub(super) own_read: Option<u64>,
    reading_own: Option<Uuid>,
    refresh_own: Option<Instant>,
    published: Option<Value>,
}

impl Wakes {
    pub(super) fn load(data_root: &Path) -> Self {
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
            published: None,
        }
    }

    fn save(&self) {
        self.saver.save_json(&self.accounts);
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }

    pub(super) fn network_changed(&mut self) {
        self.own_read = None;
        self.reading_own = None;
        self.refresh_own = None;
    }

    pub(super) fn forget_account(&mut self) {
        self.asks.clear();
        self.network_changed();
        self.hosts.send_replace(Hosts::default());
        self.busy.clear();
        self.failed.clear();
        self.published = None;
    }

    fn is_online(&self, device: &str) -> bool {
        self.hosts.borrow().online.contains(device)
    }
}

fn details_of(answer: Value) -> Result<WakeDetails> {
    match serde_json::from_value(answer) {
        Ok(EventBody::PowerResult {
            wake: Some(details),
            ..
        }) => {
            details.check()?;
            Ok(details)
        }
        Ok(EventBody::PowerError { message, .. }) => Err(Error::Refused(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}

pub(super) fn expectation(ability: WakeAbility) -> Option<Text> {
    Some(match ability {
        WakeAbility::Tested | WakeAbility::Ready => text!("Kodosi can wake it."),
        WakeAbility::Failed => cannot_wake(),
        WakeAbility::Radio => text!("Kodosi cannot wake it over Wi-Fi."),
        WakeAbility::Fix => text!("Kodosi cannot wake it. Turn on Wake-on-LAN on it."),
        WakeAbility::Unknown => return None,
    })
}

pub(super) const fn sign(ability: WakeAbility, can_test: bool) -> Option<WakeProof> {
    match ability {
        WakeAbility::Tested => Some(WakeProof::Tested),
        WakeAbility::Ready if can_test => Some(WakeProof::Untested),
        WakeAbility::Failed | WakeAbility::Radio | WakeAbility::Fix => Some(WakeProof::Blocked),
        WakeAbility::Ready | WakeAbility::Unknown => None,
    }
}

const fn away(online: bool, can_wake: bool, busy: Option<PowerBusy>) -> Option<Away> {
    if online {
        None
    } else if can_wake || matches!(busy, Some(PowerBusy::Waking)) {
        Some(Away::Asleep)
    } else {
        Some(Away::Offline)
    }
}

fn sleep_warning(ability: WakeAbility, nobody: bool) -> Option<Text> {
    match ability {
        WakeAbility::Tested | WakeAbility::Ready => nobody.then(nobody_there),
        WakeAbility::Failed | WakeAbility::Radio | WakeAbility::Fix | WakeAbility::Unknown => {
            Some(cannot_wake())
        }
    }
}

fn did_not_wake(roused: &Roused, details: &WakeDetails, helper: Option<&str>) -> Text {
    if roused.signaled {
        let firmware = match details.system {
            ComputerSystem::Mac => false,
            ComputerSystem::Windows => !details.fast_startup,
            ComputerSystem::Linux => true,
        };
        if firmware {
            text!("It did not wake. Turn on Wake-on-LAN in its BIOS.")
        } else {
            text!("It did not wake.")
        }
    } else if let Some(helper) = helper {
        text!(
            "It did not wake. Check the network connection and Kodosi's Local Network access on {helper}.",
            helper = helper
        )
    } else if roused.failed || roused.check_network_on.is_some() {
        text!("It did not wake.")
    } else {
        nobody_there()
    }
}

fn cannot_wake() -> Text {
    text!("Kodosi cannot wake it.")
}

pub(super) fn did_not_stay_asleep() -> Text {
    text!("It did not stay asleep.")
}

fn nobody_there() -> Text {
    text!("Kodosi cannot wake it from outside its network.")
}

impl Runtime {
    pub(super) fn power_event(&self) -> Value {
        let mut event = json!({"type":"power.state", "computers":self.computers()});
        if let Some(setting) = self.keeps_awake_here() {
            event["keepAwake"] = json!(setting);
        }
        event
    }

    pub(super) fn publish_power(&mut self) {
        let event = self.power_event();
        if self.wakes.published.as_ref() != Some(&event) {
            self.wakes.published = Some(event.clone());
            self.emit(event);
        }
    }

    pub(super) fn device_labels(&self) -> BTreeMap<String, String> {
        self.cached_events
            .get("devices.list")
            .and_then(|list| list["devices"].as_array())
            .into_iter()
            .flatten()
            .filter(|device| device["recoveryKey"] != true)
            .filter_map(|device| {
                Some((
                    device["deviceId"].as_str()?.to_owned(),
                    device["label"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    fn known(&self, device: &str) -> Option<&Known> {
        self.wakes
            .accounts
            .get(self.scope.user.as_ref()?)?
            .get(device)
    }

    fn sender_for(&self, sleeper: &str, details: &WakeDetails) -> bool {
        if self.wakes.own.reaches(details) {
            return true;
        }
        let hosts = self.wakes.hosts.borrow();
        let Some(known) = self
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user))
        else {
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
        let link = &self.network.inner.link;
        self.online
            && self.wakes.hosts.borrow().heard
            && link.down_since().is_none()
            && self.wakes.own_read == Some(link.connects())
    }

    fn computers(&self) -> Vec<ComputerPower> {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return Vec::new();
        };
        let labels = self.device_labels();
        let connected = self.wake_connected();
        let mut computers = Vec::from_iter(self.own_power(&identity.device_id));
        let known = self
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user));
        for (device, known) in known.into_iter().flatten() {
            if !labels.contains_key(device) || *device == identity.device_id {
                continue;
            }
            let online = self.online && self.wakes.is_online(device);
            let ability = wake::ability(&known.details, known.unreported.as_ref());
            let busy = self.wakes.busy.get(device).map(|attempt| attempt.kind);
            let usable = ability.can_signal();
            let sender = usable && connected && self.sender_for(device, &known.details);
            let failed = self.wakes.failed.get(device);
            let problem = failed
                .map(|failed| failed.message.clone())
                .or_else(|| (usable && connected && !online && !sender).then(nobody_there));
            let check_local_network = failed.is_some_and(|failed| failed.check_local_network);
            let sleep_warning = if online {
                sleep_warning(ability, !sender)
            } else {
                None
            };
            let can_wake = sender && !online && busy.is_none();
            let can_test = sender && online && busy.is_none() && !known.details.standby;
            computers.push(ComputerPower {
                device_id: device.clone(),
                system: known.details.system,
                away: away(online, can_wake, busy),
                wakes: sign(ability, can_test),
                note: expectation(ability),
                problem,
                check_local_network,
                sleep_warning,
                can_wake,
                can_test,
                busy,
                keep_awake: known.details.keep_awake,
            });
        }
        computers
    }

    pub(super) fn hosts_heard(&mut self, online: Option<Vec<String>>) {
        let hosts = Hosts {
            heard: online.is_some(),
            online: online.unwrap_or_default().into_iter().collect(),
        };
        let event = json!({"type":"devices.hosts", "deviceIds":hosts.online});
        self.cached_events
            .insert("devices.hosts".to_owned(), event.clone());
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
        self.emit(event);
    }

    pub(super) fn devices_listed(&mut self) {
        self.desktop_computers();
        if self
            .cached_events
            .get("devices.list")
            .is_some_and(|list| list["localDeviceEnrolled"] == true)
        {
            let labels = self.device_labels();
            self.wakes
                .asks
                .retain(|device, _| labels.contains_key(device));
            self.wakes
                .busy
                .retain(|device, _| labels.contains_key(device));
            self.wakes
                .failed
                .retain(|device, _| labels.contains_key(device));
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

    pub(super) fn ask_wakes(&mut self) {
        let Some(identity) = self.network.identity().filter(|identity| identity.enrolled) else {
            return;
        };
        self.read_own();
        let online = self.wakes.hosts.borrow().online.clone();
        if online.is_empty() {
            return;
        }
        let labels = self.device_labels();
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
                let changed = known.get(device).is_none_or(|known| {
                    known.details != fresh.details || known.unreported != fresh.unreported
                });
                if changed {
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
                    && let Some(known) = self
                        .wakes
                        .accounts
                        .get_mut(&user)
                        .and_then(|known| known.get_mut(device))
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

    fn read_own(&mut self) {
        let connects = self.network.inner.link.connects();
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
            .scope
            .user
            .as_ref()
            .and_then(|user| self.wakes.accounts.get(user))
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
        if connects != self.network.inner.link.connects() {
            self.read_own();
            return;
        }
        self.wakes.own_read = Some(connects);
        self.wakes.refresh_own = Some(Instant::now() + REFRESH);
        self.wakes.own = own;
        self.publish_power();
    }

    pub(super) fn start_wake(
        &mut self,
        command: &Command,
        device: &str,
        kind: PowerBusy,
    ) -> Result<()> {
        let rouse = self.rouse(device, kind == PowerBusy::Testing)?;
        self.result(command);
        let lifetime = CancellationToken::new();
        self.wakes.busy.insert(
            device.to_owned(),
            Attempt {
                kind,
                _cancel: lifetime.clone().drop_guard(),
            },
        );
        self.wakes.failed.remove(device);
        self.publish_power();
        let device = device.to_owned();
        let details = rouse.details.clone();
        let wanted = lifetime.clone();
        let rousing = lifetime.run_until_cancelled_owned(async move {
            match kind {
                PowerBusy::Waking => Tested::Roused(rouse.wake(wake::WAKE_WAIT).await),
                PowerBusy::Testing => rouse.test().await,
            }
        });
        self.spawn_for_person(rousing, move |runtime, tested| {
            if let Some(tested) = tested.filter(|_| !wanted.is_cancelled()) {
                runtime.wake_finished(&device, &details, tested);
            }
        });
        Ok(())
    }

    fn rouse(&self, device: &str, awake: bool) -> Result<Rouse> {
        self.job_capacity()?;
        let identity = self
            .network
            .identity()
            .filter(|identity| identity.enrolled)
            .ok_or_else(|| Error::Refused(text!("This device is not approved.")))?;
        let computer = self.device_labels().remove(device).ok_or_else(|| {
            Error::Refused(text!("That computer is not an approved device of yours."))
        })?;
        let Some(known) = self.known(device) else {
            return Err(Error::Refused(text!(
                "Kodosi cannot wake {computer} yet. Open Kodosi on it one time.",
                computer = computer
            )));
        };
        if self.wakes.busy.contains_key(device) {
            return Err(Error::Busy);
        }
        if awake
            && (known.details.standby
                || !wake::ability(&known.details, known.unreported.as_ref()).can_signal())
        {
            return Err(Error::Refused(text!(
                "Kodosi cannot check that {computer} wakes.",
                computer = computer
            )));
        }
        if !self.wake_connected() {
            return Err(Error::Refused(text!(
                "Kodosi could not reach the connection service."
            )));
        }
        if self.wakes.is_online(device) != awake {
            return Err(Error::Refused(if awake {
                text!("{computer} is not online.", computer = computer)
            } else {
                text!("{computer} is awake.", computer = computer)
            }));
        }
        if !self.sender_for(device, &known.details) {
            return Err(Error::Refused(nobody_there()));
        }
        let helpers = self
            .wakes
            .hosts
            .borrow()
            .online
            .iter()
            .filter(|helper| *helper != device && **helper != identity.device_id)
            .cloned()
            .collect();
        Ok(Rouse {
            network: self.network.clone(),
            own_device: identity.device_id,
            sleeper: device.to_owned(),
            details: known.details.clone(),
            helpers,
            hosts: self.wakes.hosts.subscribe(),
        })
    }

    pub(super) fn kept_awake(&mut self, device: &str, keep_awake: KeepAwake) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        let Some(known) = self
            .wakes
            .accounts
            .get_mut(&user)
            .and_then(|known| known.get_mut(device))
        else {
            return;
        };
        self.wakes.asks.remove(device);
        known.details.keep_awake = keep_awake;
        self.wakes.save();
        self.publish_power();
    }

    fn roused(&mut self, device: &str, details: &WakeDetails, roused: &Roused) {
        let labels = self.device_labels();
        if !roused.woke && !self.wakes.is_online(device) && labels.contains_key(device) {
            let helper = roused
                .check_network_on
                .as_ref()
                .and_then(|helper| labels.get(helper));
            let own_device = self.network.identity().map(|identity| identity.device_id);
            let check_local_network = !roused.signaled
                && roused.check_network_on.is_some()
                && roused.check_network_on == own_device;
            let message = if check_local_network {
                text!(
                    "It did not wake. Check the network connection and Kodosi's Local Network access on this device."
                )
            } else {
                did_not_wake(roused, details, helper.map(String::as_str))
            };
            self.wakes.failed.insert(
                device.to_owned(),
                FailedWake {
                    message,
                    check_local_network,
                },
            );
        }
        self.publish_power();
    }

    fn wake_finished(&mut self, device: &str, details: &WakeDetails, tested: Tested) {
        let Some(attempt) = self.wakes.busy.remove(device) else {
            return;
        };
        if attempt.kind == PowerBusy::Waking
            && let Tested::Roused(roused) = &tested
        {
            self.roused(device, details, roused);
            return;
        }
        let roused = match tested {
            Tested::Roused(roused) => roused,
            Tested::Refused(reason) => {
                self.wakes
                    .failed
                    .insert(device.to_owned(), FailedWake::text(reason));
                self.publish_power();
                return;
            }
            Tested::StayedAwake => {
                if self.device_labels().contains_key(device) {
                    self.wakes
                        .failed
                        .insert(device.to_owned(), FailedWake::text(did_not_stay_asleep()));
                }
                self.publish_power();
                return;
            }
            Tested::Recorded(fresh) => {
                self.wakes.asks.remove(device);
                if let Some(user) = self.scope.user.clone() {
                    let known = Known {
                        details: fresh,
                        unreported: None,
                    };
                    self.wakes
                        .accounts
                        .entry(user)
                        .or_default()
                        .insert(device.to_owned(), known);
                    self.wakes.save();
                }
                self.publish_power();
                return;
            }
        };
        if roused.woke && !roused.signaled && self.device_labels().contains_key(device) {
            self.wakes
                .failed
                .insert(device.to_owned(), FailedWake::text(did_not_stay_asleep()));
        }
        if roused.signaled
            && let Some(user) = self.scope.user.clone()
            && let Some(hardware) = wake::tested_card(details)
            && let Some(known) = self
                .wakes
                .accounts
                .get_mut(&user)
                .and_then(|known| known.get_mut(device))
        {
            known.unreported = Some(WakeTest {
                hardware: hardware.to_owned(),
                woke: roused.woke,
            });
            self.wakes.save();
        }
        self.roused(device, details, &roused);
        self.wakes.asks.remove(device);
        self.ask_wakes();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::tests::{complete_next_job, registry_fixture, sign_in};

    fn ids(ids: &[&str]) -> Option<Vec<String>> {
        Some(ids.iter().map(|id| (*id).to_owned()).collect())
    }

    fn computers() -> (Runtime, tempfile::TempDir) {
        let (mut runtime, root) = registry_fixture();
        sign_in(&mut runtime, true);
        runtime.wakes.own_read = Some(runtime.network.inner.link.connects());
        let mut devices = Vec::new();
        for (id, octet) in [("desk", 1), ("helper", 2)] {
            devices.push(json!({"deviceId":id,"label":id}));
            let details = serde_json::from_value(json!({
                "system":"mac", "links":[{"hardware":format!("02:00:00:00:00:{octet:02}"),
                "medium":"cable","address":format!("192.0.2.{octet}"),"prefix":24,"wakes":"on"}]
            }))
            .unwrap();
            runtime
                .wakes
                .accounts
                .entry("owner".into())
                .or_default()
                .insert(
                    id.into(),
                    Known {
                        details,
                        unreported: None,
                    },
                );
        }
        runtime.cached_events.insert(
            "devices.list".into(),
            json!({"localDeviceEnrolled":true,"devices":devices}),
        );
        runtime.hosts_heard(ids(&["helper"]));
        (runtime, root)
    }

    #[tokio::test]
    async fn losing_approval_cancels_pending_signals_before_the_worker_starts() {
        for removed in [true, false] {
            let (mut runtime, _root) = computers();
            runtime.jobs.shutdown().await;
            let command = Command::Wake {
                device_id: "desk".into(),
                request_id: Uuid::now_v7().to_string(),
            };
            runtime
                .start_wake(&command, "desk", PowerBusy::Waking)
                .unwrap();
            if removed {
                runtime.cached_events.get_mut("devices.list").unwrap()["devices"] = json!([]);
                runtime.devices_listed();
                assert!(runtime.known("desk").is_none());
            } else {
                runtime.wakes.forget_account();
            }
            complete_next_job(&mut runtime).await;
            assert!(runtime.wakes.busy.is_empty() && runtime.wakes.failed.is_empty());
        }
    }
}
