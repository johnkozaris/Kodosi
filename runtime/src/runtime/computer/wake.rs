//! How this computer sleeps, and what it does to wake others.

use super::{Here, Runtime};
use crate::{
    Command, Error, Result,
    protocol::{ComputerPower, ComputerSystem, KeepAwake, Reply, WakeDetails, WakeTest},
    runtime::wake::{did_not_stay_asleep, expectation, sign},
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

    /// This computer in the list of the person's computers, once it knows its own network.
    pub(in crate::runtime) fn own_power(&self, device: &str) -> Option<ComputerPower> {
        self.wakes.own_read?;
        let power = &self.here.power;
        let details = self
            .wakes
            .own
            .details(power.keeps_awake(), power.tested().cloned());
        let ability = wake::ability(&details, None);
        Some(ComputerPower {
            device_id: device.to_owned(),
            system: ComputerSystem::this(),
            away: None,
            wakes: sign(ability, false),
            note: expectation(ability),
            problem: None,
            check_local_network: false,
            sleep_warning: None,
            can_wake: false,
            can_test: false,
            busy: None,
            keep_awake: details.keep_awake,
        })
    }

    pub(in crate::runtime) fn desktop_computers(&self) {
        let online = self.wakes.hosts.borrow();
        let labels = self.lists.device_names();
        self.here
            .services
            .desktop
            .computers(&labels, &online.online);
    }
}
