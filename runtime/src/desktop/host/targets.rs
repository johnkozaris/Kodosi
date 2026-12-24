//! The windows of this computer and how one is chosen.

use std::{collections::HashMap, hash::BuildHasher as _, mem::DropGuard};

use kodosi_os::process::Identity;
use screen::{Listing, link::Window as Source};
use uuid::Uuid;

use super::{
    Caller, Session, lock,
    run::{self, Grant, WindowRun},
    viewer::Viewer,
};
use crate::{
    desktop::{DesktopCode as Code, DesktopComputer, DesktopWindow},
    network::BackendClient,
};

pub(super) struct WindowEntry {
    pub(super) window: DesktopWindow,
    source: Source,
    process: Identity,
}

impl WindowEntry {
    pub(super) fn is(&self, target: &run::Target) -> bool {
        target.process == self.process && target.binding.target == self.source.identity()
    }
}

impl DesktopWindow {
    pub(super) fn matches(&self, name: &str) -> bool {
        self.title.to_lowercase().contains(name) || self.app.to_lowercase().contains(name)
    }
}

pub(super) fn select<'a>(
    windows: impl Iterator<Item = &'a DesktopWindow>,
    name: &str,
) -> Result<usize, Code> {
    let name = name.trim().to_lowercase();
    let mut rank = 0;
    let mut selected = Err(Code::WindowNotFound);
    for (index, window) in windows.enumerate() {
        let score = if window.key == name {
            4
        } else if name.starts_with('@') {
            continue;
        } else if window.title.to_lowercase() == name {
            3
        } else if window.app.to_lowercase() == name {
            2
        } else if window.matches(&name) {
            1
        } else {
            continue;
        };
        if score > rank {
            selected = Ok(index);
            rank = score;
        } else if score == rank {
            selected = Err(Code::AmbiguousWindow);
        }
    }
    selected
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|letter| !letter.is_control())
        .take(256)
        .collect()
}

fn caption(source: &Source) -> String {
    let (app, title) = (source.app.trim(), source.title.trim());
    if title.is_empty() {
        plain(app)
    } else if app.is_empty() || title == app || title.starts_with(&format!("{app} ")) {
        plain(title)
    } else {
        plain(&format!("{app} - {title}"))
    }
}

impl Session {
    pub(super) async fn catalog(&self) -> Result<(Listing, Vec<WindowEntry>), Code> {
        let listing = self.host.0.screen.windows().await;
        let listing = listing.ok_or(Code::Unsupported)?;
        #[cfg(target_os = "linux")]
        if listing.login.is_none() {
            return Err(Code::WindowIdentityUnavailable);
        }
        let current = listing.current.borrow();
        if let Some(away) = current.away {
            return Err(match away {
                screen::link::Away::Locked => Code::Locked,
                screen::link::Away::Asleep => Code::Asleep,
                screen::link::Away::AnotherAccount => Code::AnotherAccount,
            });
        }
        if !current.access.screen {
            return Err(Code::RecordingRequired);
        }
        if !current.access.input {
            return Err(Code::AccessibilityRequired);
        }
        let mut processes = HashMap::new();
        let mut windows = Vec::new();
        for source in &current.windows {
            if source.native == 0
                || source.pid == std::process::id()
                || source.width <= 0.
                || source.height <= 0.
            {
                continue;
            }
            let process = processes
                .entry(source.pid)
                .or_insert_with(|| Identity::of(source.pid));
            let Some(process) = *process else {
                continue;
            };
            let key = self.host.0.keys.hash_one((process, source.native));
            windows.push(WindowEntry {
                window: DesktopWindow {
                    key: format!("@{key:016x}"),
                    app: plain(&source.app),
                    title: plain(&source.title),
                },
                source: source.clone(),
                process,
            });
        }
        drop(current);
        Ok((listing, windows))
    }

    /// Whether this program may use windows through this session at all.
    pub(super) fn private(&self, caller: Caller) -> bool {
        self.open()
            && caller.live()
            && match (&self.channel.origin, caller) {
                (None, Caller::Local(_) | Caller::Takeover) => true,
                (Some(origin), Caller::Peer) => !origin.ended.is_cancelled() && self.watchable(),
                _ => false,
            }
    }

    pub(super) fn bind(&self, run: &mut WindowRun, listing: &Listing, entry: &WindowEntry) {
        let mut binding = listing.bind(entry.source.identity());
        if let Some(origin) = &self.channel.origin {
            binding = binding.operated_from(origin.name(&self.host));
        }
        run.state.window = Some(caption(&entry.source));
        run.target = Some(run::Target {
            process: entry.process,
            app: None,
            binding,
        });
    }

    /// Takes the one place for a window. From here on every way out ends it.
    pub(super) fn install(&self, run: WindowRun) -> Result<Grant, Code> {
        let mut held = lock(&self.host.0.run);
        if held.is_some() {
            return Err(Code::Busy);
        }
        if !self.private(run.program) {
            return Err(Code::Refused);
        }
        *lock(&self.channel.ended) = None;
        let grant = run.grant();
        *held = Some(run);
        self.channel.changed();
        Ok(grant)
    }

    /// The owner takes a window of this computer without an agent.
    pub(super) async fn open_live(&self, pid: u32, window: u32) -> Result<(), Code> {
        let (listing, entries) = self.catalog().await?;
        let mut entries = entries.iter();
        let entry = entries
            .find(|entry| entry.process.pid == pid && entry.source.id == window)
            .ok_or(Code::TargetGone)?;
        let mut run = WindowRun::new(&self.channel, Caller::Takeover, Uuid::now_v7());
        self.bind(&mut run, &listing, entry);
        self.enter(run, Some(&Viewer::Local)).await.map(drop)
    }

    /// Takes a window of this computer into use.
    pub(super) async fn enter(
        &self,
        run: WindowRun,
        director: Option<&Viewer>,
    ) -> Result<Grant, Code> {
        let target = run.target.as_ref().ok_or(Code::TargetGone)?;
        let binding = target.binding.clone();
        let grant = self.install(run)?;
        let abandoned = self.guard(&grant, Code::TargetGone);
        self.monitor(&grant.run, &binding);
        let _transition = self.host.0.transitions.lock().await;
        self.begin(&binding, &grant, false, director).await?;
        DropGuard::dismiss(abandoned);
        Ok(grant)
    }

    /// The computer that a name means, or none for this one.
    pub(super) fn destination(
        &self,
        device: Option<&str>,
    ) -> Result<Option<DesktopComputer>, Code> {
        let Some(device) = device else {
            return Ok(None);
        };
        if self.channel.origin.is_some() {
            return Err(Code::Refused);
        }
        let me = self.host.0.network.get().and_then(BackendClient::identity);
        if device == "here" || me.is_some_and(|me| me.device_id == device) {
            return Ok(None);
        }
        let computers = lock(&self.host.0.computers);
        let computer = computers.iter().find(|computer| computer.device == device);
        computer.cloned().map(Some).ok_or(Code::Offline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_matches_outrank_partial_names_and_only_current_refs_break_ties() {
        let window = |key: &str, title: &str| DesktopWindow {
            key: key.into(),
            title: title.into(),
            app: "Editor".into(),
        };
        let windows = [
            window("@1", "Draft copy"),
            window("@2", "Draft copy"),
            window("@3", "Draft"),
            window("@4", "@gone"),
        ];
        let find = |name| select(windows.iter(), name);
        assert_eq!(find(" draFT "), Ok(2));
        assert_eq!(find("Editor"), Err(Code::AmbiguousWindow));
        assert_eq!(find("Draft copy"), Err(Code::AmbiguousWindow));
        assert_eq!(find("cop"), Err(Code::AmbiguousWindow));
        assert_eq!(find("@2"), Ok(1));
        assert_eq!(find("@gone"), Err(Code::WindowNotFound));
        assert_eq!(find("missing"), Err(Code::WindowNotFound));
    }
}
