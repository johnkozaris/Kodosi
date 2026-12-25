//! How this computer sleeps, and what it does to wake others.

use super::{Here, Runtime};
use crate::{
    Command, Error, Result,
    protocol::{ComputerPower, ComputerSystem, KeepAwake, Reply, WakeDetails, WakeTest},
    runtime::{
        person::wake::{
            attempt::did_not_stay_asleep,
            list::{expectation, sign},
        },
        sessions::entry::this_computer,
    },
    text::Text,
    wake::{self, OwnNetwork},
};

impl Here {
    pub(in crate::runtime) fn keeps_awake(&self) -> Option<KeepAwake> {
        Some(self.power.keeps_awake())
    }
}

impl Runtime {
    pub(super) fn describe_wake(&mut self, command: &Command) -> Result<()> {
        self.job_capacity()?;
        let network = self.network.clone();
        let reading = async move { Ok(OwnNetwork::read(&network, |_| true).await) };
        self.spawn_for(command, reading, |runtime, command, own| {
            let power = &runtime.here.power;
            let wake = own.details(power.keeps_awake(), power.tested().cloned());
            let reply = match command {
                Command::RecordWakeTest { .. } => Reply::WakesNow { wake },
                _ => Reply::Wakes { wake },
            };
            runtime.reply(command, reply);
            Ok(())
        });
        Ok(())
    }

    pub(super) fn record_wake_test(&mut self, command: &Command, test: WakeTest) -> Result<()> {
        self.job_capacity()?;
        if !self.here.power.record_test(test) {
            return Err(Error::Refused(did_not_stay_asleep()));
        }
        self.describe_wake(command)
    }

    pub(super) fn signal_wake(&mut self, command: &Command, sleeper: &WakeDetails) -> Result<()> {
        self.job_capacity()?;
        let network = self.network.clone();
        let sleeper = sleeper.clone();
        let signaling = async move {
            let own = OwnNetwork::read_for(&network, &sleeper).await;
            tokio::task::spawn_blocking(move || own.signal(&sleeper))
                .await
                .map_err(|error| Error::Text(Text::plain(error.to_string())))
        };
        self.spawn_for(command, signaling, |runtime, command, signal| {
            runtime.reply(command, Reply::Signaled { signal });
            Ok(())
        });
        Ok(())
    }

    /// This computer in the list of the person's computers. It has an id once somebody is signed in, and it
    /// says how it wakes once it knows its own network.
    pub(in crate::runtime) fn own_computer(&self, device: Option<&str>) -> Option<ComputerPower> {
        let power = &self.here.power;
        let keep_awake = power.keeps_awake();
        let ability = self
            .wakes
            .own_details(keep_awake, power.tested().cloned())
            .map(|details| wake::ability(&details, None));
        let name = device.and_then(|device| self.lists.device_names().remove(device));
        let here = this_computer();
        Some(ComputerPower {
            kind: name.is_some().then(|| here.clone()),
            here: true,
            online: true,
            system: Some(ComputerSystem::this()),
            wakes: ability.and_then(|ability| sign(ability, false)),
            note: ability.and_then(expectation),
            keep_awake: Some(keep_awake),
            ..ComputerPower::named(
                device.unwrap_or_default().to_owned(),
                name.map_or(here, Text::verbatim),
            )
        })
    }

    pub(in crate::runtime) fn desktop_computers(&self) {
        let online = self.wakes.hosts();
        let labels = self.lists.device_names();
        self.here
            .services
            .desktop
            .computers(&labels, &online.online);
    }
}
