//! One attempt to wake a computer, or to test that it wakes, and what to say when it stays asleep.

use tokio_util::sync::{CancellationToken, DropGuard};

use super::{Known, list::nobody_there};
use crate::{
    Command, Error, Result,
    protocol::{ComputerSystem, PowerBusy, WakeDetails, WakeTest},
    runtime::Runtime,
    text::Text,
    wake::{self, Rouse, Roused, Tested},
};

pub(super) struct Attempt {
    pub(super) kind: PowerBusy,
    _cancel: DropGuard,
}

pub(super) struct FailedWake {
    pub(super) message: Text,
    pub(super) check_local_network: bool,
}

impl FailedWake {
    pub(super) const fn text(message: Text) -> Self {
        Self {
            message,
            check_local_network: false,
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn start_wake(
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
        let computer = self.lists.device_names().remove(device).ok_or_else(|| {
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

    fn wake_finished(&mut self, device: &str, details: &WakeDetails, tested: Tested) {
        // An attempt for a computer that is gone from the account is gone too.
        let Some(attempt) = self.wakes.busy.remove(device) else {
            return;
        };
        let problem = match tested {
            Tested::Refused(reason) => Some(reason),
            Tested::StayedAwake => Some(did_not_stay_asleep()),
            Tested::Recorded(details) => {
                self.wakes.asks.remove(device);
                if let Some(known) = self.known_mut(device) {
                    *known = Known {
                        details,
                        unreported: None,
                    };
                    self.wakes.save();
                }
                None
            }
            Tested::Roused(roused) if attempt.kind == PowerBusy::Testing => {
                if roused.signaled
                    && let Some(hardware) = wake::tested_card(details)
                    && let Some(known) = self.known_mut(device)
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
                (roused.woke && !roused.signaled).then(did_not_stay_asleep)
            }
            Tested::Roused(roused) => {
                self.roused(device, details, &roused);
                None
            }
        };
        if let Some(problem) = problem {
            let failed = FailedWake::text(problem);
            self.wakes.failed.insert(device.to_owned(), failed);
        }
        self.publish_power();
    }

    /// Says why the computer still sleeps, unless it woke by itself meanwhile.
    fn roused(&mut self, device: &str, details: &WakeDetails, roused: &Roused) {
        if roused.woke || self.wakes.is_online(device) {
            return;
        }
        let own_device = self.network.identity().map(|identity| identity.device_id);
        let check_local_network = !roused.signaled
            && roused.check_network_on.is_some()
            && roused.check_network_on == own_device;
        let message = if check_local_network {
            text!(
                "It did not wake. Check the network connection and Kodosi's Local Network access on this device."
            )
        } else {
            let labels = self.lists.device_names();
            let helper = roused.check_network_on.as_ref();
            let helper = helper.and_then(|helper| labels.get(helper));
            did_not_wake(roused, details, helper.map(String::as_str))
        };
        let failed = FailedWake {
            message,
            check_local_network,
        };
        self.wakes.failed.insert(device.to_owned(), failed);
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

pub(in crate::runtime) fn did_not_stay_asleep() -> Text {
    text!("It did not stay asleep.")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::*;
    use crate::{
        EventBody,
        protocol::DeviceEntry,
        runtime::tests::{complete_next_job, registry_fixture, sign_in},
    };

    fn ids(ids: &[&str]) -> Option<Vec<String>> {
        Some(ids.iter().map(|id| (*id).to_owned()).collect())
    }

    fn devices_list(devices: &[&str]) -> EventBody {
        let device = |id: &&str| DeviceEntry {
            device_id: (*id).to_owned(),
            label: (*id).to_owned(),
            cert_issued_at_ms: 0,
            recovery_key: false,
            removal: crate::text::Text::plain(""),
        };
        EventBody::DevicesList {
            devices: devices.iter().map(device).collect(),
            reset: None,
        }
    }

    fn computers() -> (Runtime, tempfile::TempDir) {
        let (mut runtime, root) = registry_fixture();
        sign_in(&mut runtime, true);
        runtime.wakes.own_read = Some(runtime.network.link().connects());
        for (id, octet) in [("desk", 1), ("helper", 2)] {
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
        runtime.lists.keep(devices_list(&["desk", "helper"]));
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
                runtime.lists.keep(devices_list(&["helper"]));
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
