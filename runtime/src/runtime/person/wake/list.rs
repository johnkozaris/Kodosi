//! The person's computers as the apps list them, with what each can do now and what to say of it.

use crate::{
    EventBody,
    protocol::{Away, ComputerPower, ComputerSystem, DeviceEntry, PowerBusy, WakeProof},
    runtime::{Runtime, person::wake::Known},
    text::Text,
    wake::{self, WakeAbility},
};

impl Runtime {
    pub(in crate::runtime) fn power_event(&self) -> EventBody {
        EventBody::PowerState {
            keep_awake: self.here.keeps_awake(),
            computers: self.computers(),
        }
    }

    pub(in crate::runtime) fn publish_power(&mut self) {
        let told = (self.here.keeps_awake(), self.computers());
        if self.wakes.told.as_ref() != Some(&told) {
            self.wakes.told = Some(told);
            self.emit(self.power_event());
        }
        self.tell_dosi_status(true);
    }

    /// The person's computers as the apps list them: this one first, if it is a computer, then every other
    /// device that is online as a computer or that has said how it wakes, in the order of the list of devices.
    pub(in crate::runtime) fn computers(&self) -> Vec<ComputerPower> {
        let identity = self.network.identity();
        let own = identity.filter(|identity| identity.enrolled);
        let own = own.as_ref().map(|identity| identity.device_id.as_str());
        let mut computers = Vec::from_iter(self.own_computer(own));
        let Some(own) = own else {
            return computers;
        };
        let connected = self.wake_connected();
        for device in self.lists.devices() {
            if device.recovery_key || device.device_id == own {
                continue;
            }
            let online = self.online && self.wakes.is_online(&device.device_id);
            let label = Text::verbatim(device.label.clone());
            match self.known(&device.device_id) {
                Some(known) => {
                    computers.push(self.known_computer(device, label, known, online, connected));
                }
                // It is online and has not said how it wakes yet.
                None if online => computers.push(ComputerPower {
                    online,
                    can_start: true,
                    ..ComputerPower::named(device.device_id.clone(), label)
                }),
                None => {}
            }
        }
        computers
    }

    fn known_computer(
        &self,
        device: &DeviceEntry,
        label: Text,
        known: &Known,
        online: bool,
        connected: bool,
    ) -> ComputerPower {
        let id = &device.device_id;
        let ability = wake::ability(&known.details, known.unreported.as_ref());
        let busy = self.wakes.busy.get(id).map(|attempt| attempt.kind);
        let usable = ability.can_signal();
        let sender = usable && connected && self.sender_for(id, &known.details);
        let failed = self.wakes.failed.get(id);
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
        let away = away(online, can_wake, busy);
        ComputerPower {
            online,
            can_start: online,
            can_sleep: online && busy.is_none(),
            kind: Some(kind(known.details.system, away)),
            system: Some(known.details.system),
            away,
            wakes: sign(ability, can_test),
            note: expectation(ability),
            problem,
            check_local_network,
            sleep_warning,
            can_wake,
            can_test,
            busy,
            keep_awake: Some(known.details.keep_awake),
            ..ComputerPower::named(id.clone(), label)
        }
    }
}

pub(in crate::runtime) fn expectation(ability: WakeAbility) -> Option<Text> {
    Some(match ability {
        WakeAbility::Tested | WakeAbility::Ready => text!("Kodosi can wake it."),
        WakeAbility::Failed => cannot_wake(),
        WakeAbility::Radio => text!("Kodosi cannot wake it over Wi-Fi."),
        WakeAbility::Fix => text!("Kodosi cannot wake it. Turn on Wake-on-LAN on it."),
        WakeAbility::Unknown => return None,
    })
}

pub(in crate::runtime) const fn sign(ability: WakeAbility, can_test: bool) -> Option<WakeProof> {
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

/// What a computer is and whether it is away, in a few words.
fn kind(system: ComputerSystem, away: Option<Away>) -> Text {
    let system = match system {
        ComputerSystem::Mac => "Mac",
        ComputerSystem::Windows => "Windows",
        ComputerSystem::Linux => "Linux",
    };
    match away {
        None => Text::verbatim(system),
        Some(Away::Asleep) => text!("{system} · Asleep", system = system),
        Some(Away::Offline) => text!("{system} · Offline", system = system),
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

fn cannot_wake() -> Text {
    text!("Kodosi cannot wake it.")
}

pub(super) fn nobody_there() -> Text {
    text!("Kodosi cannot wake it from outside its network.")
}
