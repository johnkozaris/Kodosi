//! Keeps this computer awake while an agent works or somebody looks.

use std::{io, path::Path, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{sync::watch, time::Instant};

use super::{Here, Runtime};
use crate::{
    Command, Error, Result,
    network::Moment,
    protocol::{KeepAwake, SessionEntry, SessionKind, WakeTest},
    saver::Saver,
};

const AFTER_WORK: Duration = Duration::from_mins(5);
const REASON: &str = "Kodosi keeps this computer awake";
const ANSWER_LEAVES: Duration = Duration::from_secs(1);
const SLEEP_STARTS: Duration = Duration::from_mins(1);
const POWER_CHECK: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Awake,
    Plugged,
    Idle,
    Off,
}

type Hold<Held> = Arc<dyn Fn() -> Option<Held> + Send + Sync>;
type OnBattery = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    keep_awake: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tested: Option<WakeTest>,
}

pub(super) struct Power {
    saved: Saved,
    sleeping: bool,
    slept: bool,
    agents_work: bool,
    dosi_works: bool,
    installs: bool,
    wanted: watch::Sender<Wanted>,
    saver: Saver,
}

impl Power {
    pub(super) fn load(data_root: &Path) -> Self {
        Self::with(
            data_root,
            || {
                kodosi_os::power::Awake::hold(REASON)
                    .inspect_err(|error| {
                        tracing::warn!(%error, "this computer can go to sleep by itself");
                    })
                    .ok()
            },
            kodosi_os::power::on_battery,
        )
    }

    #[cfg(test)]
    pub(super) fn unheld(data_root: &Path) -> Self {
        Self::with(data_root, || None::<()>, || false)
    }

    fn with<Held: Send + 'static>(
        data_root: &Path,
        hold: impl Fn() -> Option<Held> + Send + Sync + 'static,
        on_battery: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        let (saved, saver) = Saver::load(data_root.join("power.json"), "the power setting");
        let (wanted, changes) = watch::channel(Wanted::Off);
        tokio::spawn(keep(changes, Arc::new(hold), Arc::new(on_battery)));
        let power = Self {
            saved,
            sleeping: false,
            slept: false,
            agents_work: false,
            dosi_works: false,
            installs: false,
            wanted,
            saver,
        };
        power.want();
        power
    }

    pub(super) const fn keeps_awake(&self) -> KeepAwake {
        self.saved.keep_awake
    }

    pub(super) fn keep_awake(&mut self, keep_awake: KeepAwake) -> bool {
        if self.saved.keep_awake == keep_awake {
            return false;
        }
        self.saved.keep_awake = keep_awake;
        self.saver.save_json(&self.saved);
        self.want();
        true
    }

    pub(super) const fn tested(&self) -> Option<&WakeTest> {
        self.saved.tested.as_ref()
    }

    pub(super) fn record_test(&mut self, test: WakeTest) -> bool {
        if test.woke && !self.slept {
            return false;
        }
        self.saved.tested = Some(test);
        self.saver.save_json(&self.saved);
        true
    }

    pub(super) fn agents_work(&mut self, working: bool) {
        self.agents_work = working;
        self.want();
    }

    pub(super) fn dosi_works(&mut self, working: bool) {
        if self.dosi_works != working {
            self.dosi_works = working;
            self.want();
        }
    }

    pub(super) fn installs(&mut self, installs: bool) {
        if self.installs != installs {
            self.installs = installs;
            self.want();
        }
    }

    pub(super) const fn installing(&self) -> bool {
        self.installs
    }

    /// Whether the computer is on its way to sleep.
    const fn goes_to_sleep(&self) -> bool {
        self.sleeping
    }

    const fn sleep_starts(&mut self) {
        self.sleeping = true;
        self.slept = false;
    }

    /// The computer is back. `slept` says whether it really slept, so that a test of its waking counts.
    const fn sleep_ended(&mut self, slept: bool) {
        self.sleeping = false;
        self.slept = slept;
    }

    fn want(&self) {
        let wanted = match self.saved.keep_awake {
            KeepAwake::Never => Wanted::Off,
            _ if self.agents_work || self.dosi_works || self.installs => Wanted::Awake,
            KeepAwake::Always => Wanted::Plugged,
            KeepAwake::Agents => Wanted::Idle,
        };
        self.wanted
            .send_if_modified(|now| std::mem::replace(now, wanted) != wanted);
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

fn agent_works(entry: &SessionEntry) -> bool {
    entry.kind == SessionKind::Local
        && entry.program.is_some()
        && (entry.working || entry.helpers > 0)
}

impl Here {
    pub(super) fn follow_agents(&mut self, entries: &[SessionEntry]) {
        self.power.agents_work(entries.iter().any(agent_works));
    }
}

impl Runtime {
    pub(super) fn keep_awake(&mut self, command: &Command, keep_awake: KeepAwake) {
        if self.here.power.keep_awake(keep_awake) {
            self.publish_power();
        }
        self.result(command);
    }

    pub(super) fn sleep(&mut self, command: &Command) -> Result<()> {
        if self.here.power.goes_to_sleep() {
            return Err(Error::Busy);
        }
        self.job_capacity()?;
        let checking = async {
            tokio::task::spawn_blocking(kodosi_os::power::can_sleep)
                .await
                .map_err(io::Error::other)
                .flatten()
                .map_err(|error| {
                    tracing::warn!(%error, "this computer cannot be put to sleep");
                    Error::Refused(text!(
                        "{computer} does not let Kodosi put it to sleep.",
                        computer = crate::network::host_label()
                    ))
                })
        };
        self.spawn_for(command, checking, |runtime, command, ()| {
            runtime.go_to_sleep(command)
        });
        Ok(())
    }

    fn go_to_sleep(&mut self, command: &Command) -> Result<()> {
        if self.here.power.goes_to_sleep() {
            return Err(Error::Busy);
        }
        self.here.services.desktop.revoke();
        self.here.power.sleep_starts();
        self.result(command);
        let network = self.network.clone();
        let sleeping = async move {
            tokio::time::sleep(ANSWER_LEAVES).await;
            network.pause().await;
            let before = Moment::now();
            let result = tokio::task::spawn_blocking(kodosi_os::power::sleep)
                .await
                .map_err(io::Error::other)
                .flatten();
            let slept = match &result {
                Ok(kodosi_os::power::Sleep::Starts) => {
                    let until = Instant::now() + SLEEP_STARTS;
                    while Instant::now() < until && !before.slept_until(Moment::now()) {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    before.slept_until(Moment::now())
                }
                Ok(kodosi_os::power::Sleep::Ended) => before.slept_through(Moment::now()),
                Err(_) => false,
            };
            if let Err(error) = result {
                tracing::warn!(%error, "this computer did not go to sleep");
            }
            slept
        };
        self.spawn(sleeping, |runtime, slept, _| {
            runtime.here.power.sleep_ended(slept);
            runtime.network.resume();
            runtime.views.retry_all_now();
        });
        Ok(())
    }
}

#[derive(Default)]
struct Grace {
    working: bool,
    until: Option<Instant>,
}

impl Grace {
    fn update(&mut self, wanted: Wanted, now: Instant) {
        if self.working && wanted != Wanted::Awake {
            self.until = Some(now + AFTER_WORK);
        }
        self.working = wanted == Wanted::Awake;
        if matches!(wanted, Wanted::Off | Wanted::Awake) || self.until.is_some_and(|at| at <= now) {
            self.until = None;
        }
    }
}

async fn keep<Held: Send + 'static>(
    mut wanted: watch::Receiver<Wanted>,
    hold: Hold<Held>,
    on_battery: OnBattery,
) {
    let mut awake = None;
    let mut grace = Grace::default();
    loop {
        let now = *wanted.borrow_and_update();
        grace.update(now, Instant::now());
        let keeps = match now {
            Wanted::Awake => true,
            Wanted::Plugged => !runs_on_battery(&on_battery).await,
            Wanted::Idle | Wanted::Off => false,
        };
        if keeps && awake.is_none() {
            let hold = Arc::clone(&hold);
            awake = tokio::task::spawn_blocking(move || hold())
                .await
                .ok()
                .flatten();
        } else if !keeps && grace.until.is_none() {
            release(&mut awake).await;
        }
        let check = (now == Wanted::Plugged || (keeps && awake.is_none()))
            .then(|| Instant::now() + POWER_CHECK);
        let next = grace.until.into_iter().chain(check).min();
        tokio::select! {
            changed = wanted.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            () = wait_until(next) => {}
        }
    }
    release(&mut awake).await;
}

async fn runs_on_battery(on_battery: &OnBattery) -> bool {
    let on_battery = Arc::clone(on_battery);
    tokio::task::spawn_blocking(move || on_battery())
        .await
        .unwrap_or(false)
}

async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn release<Held: Send + 'static>(awake: &mut Option<Held>) {
    if let Some(awake) = awake.take() {
        drop(tokio::task::spawn_blocking(move || drop(awake)).await);
    }
}
