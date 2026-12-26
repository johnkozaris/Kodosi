//! The host of this computer, as a command runs or stops it.

use std::time::Duration;

use serde_json::json;
use tokio::{sync::broadcast::error::RecvError, time::Instant};

use super::{output, print_json};
use crate::{Config, EventBody, HostKind, Result, clock::until, local_host, protocol::SessionKind};

/// Ends a host in the background once nothing needs it.
struct IdleWatch {
    enabled: bool,
    has_sessions: bool,
    dosi_working: bool,
    since: Option<Instant>,
}

impl IdleWatch {
    const GRACE: Duration = Duration::from_secs(30);

    const fn new(enabled: bool) -> Self {
        Self {
            enabled,
            has_sessions: false,
            dosi_working: false,
            since: None,
        }
    }

    fn observe(&mut self, event: &EventBody) {
        match event {
            EventBody::SessionsSnapshot { sessions, .. } => {
                self.has_sessions = sessions
                    .iter()
                    .any(|session| session.kind == SessionKind::Local);
            }
            EventBody::DosiStatus { dosi } => self.dosi_working = dosi.works_here,
            _ => {}
        }
    }

    fn refresh(&mut self, snapshot: &[crate::Event]) {
        for event in snapshot {
            self.observe(&event.event);
        }
    }

    fn deadline(&mut self, clients: usize, now: Instant) -> Option<Instant> {
        if !self.enabled || self.has_sessions || self.dosi_working || clients > 0 {
            self.since = None;
            return None;
        }
        Some(*self.since.get_or_insert(now) + Self::GRACE)
    }
}

pub(super) async fn run(config: Config, json: bool) -> Result<()> {
    let mut idle = IdleWatch::new(config.host == HostKind::Background);
    let mut end = kodosi_os::process::EndRequest::new()?;
    crate::diagnostics::install(&config.data_root, crate::diagnostics::Role::Host);
    #[cfg(unix)]
    if let Err(error) = kodosi_os::process::raise_open_file_limit() {
        tracing::warn!(%error, "could not raise the host's open file limit");
    }
    let runtime = crate::start(config).await?;
    let result = async {
        let mut events = runtime.subscribe_events();
        let mut clients = runtime.local_clients();
        idle.refresh(&runtime.snapshot().await?);
        loop {
            let deadline = idle.deadline(*clients.borrow(), Instant::now());
            tokio::select! {
                interrupted = tokio::signal::ctrl_c() => {
                    interrupted?;
                    break;
                }
                () = end.received() => break,
                () = runtime.stopped() => break,
                () = until(deadline) => {
                    idle.refresh(&runtime.snapshot().await?);
                    let now = Instant::now();
                    if idle.deadline(*clients.borrow(), now).is_some_and(|at| at <= now) {
                        break;
                    }
                }
                changed = clients.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                event = events.recv() => match event {
                    Ok(event) => {
                        idle.observe(&event.event);
                        if json && event.recipient.is_none() {
                            print_json(&event)?;
                        }
                    }
                    Err(RecvError::Lagged(_)) => idle.refresh(&runtime.snapshot().await?),
                    Err(RecvError::Closed) => break,
                },
            }
        }
        Ok(())
    }
    .await;
    runtime.shutdown().await;
    drop(runtime);
    result
}

pub(super) async fn stop(config: &Config, force: bool, json: bool) -> Result<()> {
    local_host::stop_other_host(&config.data_root, force, false).await?;
    output(&json!({"stopped":true}), json, "The Kodosi host stopped.")
}
