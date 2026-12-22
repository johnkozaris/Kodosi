//! What only a computer has: the sessions that run on it, and everything around them. The rest of
//! the runtime reaches it through the functions here. `phone.rs` has the same functions for a
//! device that runs no sessions.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use uuid::Uuid;

use super::{MAX_JOBS, MAX_SESSIONS, Origin, Runtime, RuntimeHandle, entry, events, saver, target};
use crate::{
    Command, Config, Error, Result,
    dosi::Chat,
    local_host::{HostDescription, HostLock, LocalServer},
    network::{BackendClient, RemoteSession},
    protocol::{SessionEntry, SessionStatus},
};
use local::{Local, remove_files};

mod branch;
mod calls;
mod canvas;
mod changes;
mod commands;
mod creation;
mod dosi;
mod dosi_canvas;
mod local;
mod look;
pub(super) mod meeting;
pub(super) mod messages;
pub(super) mod power;
mod providers;
mod publish;
mod restart;
pub(super) mod restore;
mod terminal;
mod wake;

pub(crate) use publish::not_published;

pub(super) type Dosi = crate::dosi::Engine;

/// The state of a computer's part.
pub(super) struct Here {
    pub(super) config: Config,
    pub(super) launcher: Arc<crate::agents::Launcher>,
    pub(super) services: crate::canvas::CanvasServices,
    pub(super) links: crate::chat::Links,
    pub(super) local: HashMap<Uuid, Local>,
    pub(super) creating: HashMap<Uuid, Command>,
    pub(super) restore: restore::Restore,
    pub(super) restart: restart::Restart,
    pub(super) recent: crate::folders::Recent,
    pub(super) look: look::HostLook,
    pub(super) power: power::Power,
    pub(super) mentions: messages::Mentions,
    pub(super) agent_changes: changes::AgentChanges,
    pub(super) meeting: Option<meeting::Active>,
    pub(super) dosi_canvas: Option<Box<dosi_canvas::DosiCanvas>>,
    pub(super) dosi_shown: dosi_canvas::Kept,
    dosi_runs: mpsc::Receiver<crate::dosi::Run>,
    pub(super) terminals_owner: Option<String>,
    pub(super) sign_in_origin: Option<Origin>,
    pub(super) cleanup: tokio_util::task::TaskTracker,
    /// Count up with each change of the sessions and of what Dosi writes, for devices that ask.
    pub(super) details: watch::Sender<u64>,
    pub(super) dosi_live: watch::Sender<u64>,
}

impl Here {
    pub(super) fn new(
        config: Config,
        launcher: Arc<crate::agents::Launcher>,
        services: crate::canvas::CanvasServices,
        links: crate::chat::Links,
        restore: restore::Restore,
        dosi_runs: mpsc::Receiver<crate::dosi::Run>,
    ) -> Self {
        let root = &config.data_root;
        Self {
            launcher,
            services,
            links,
            local: HashMap::new(),
            creating: HashMap::new(),
            terminals_owner: restore.owner(),
            restore,
            restart: restart::Restart::default(),
            recent: crate::folders::Recent::load(root),
            look: look::HostLook::load(root),
            power: power::Power::load(root),
            mentions: messages::Mentions::default(),
            agent_changes: changes::AgentChanges::default(),
            meeting: None,
            dosi_canvas: None,
            dosi_shown: dosi_canvas::Kept::load(root),
            dosi_runs,
            sign_in_origin: None,
            cleanup: tokio_util::task::TaskTracker::new(),
            details: watch::channel(0).0,
            dosi_live: watch::channel(0).0,
            config,
        }
    }
}

impl Here {
    /// The same as `open` gives, but nothing outside the data folder runs or hears of it.
    #[cfg(test)]
    pub(super) fn unopened(config: Config) -> (Self, Dosi) {
        let root = config.data_root.clone();
        let launcher = launcher(&config);
        let (dosi, runs) = dosi_engine(&config, &launcher);
        let services = crate::canvas::CanvasServices::new(&root, true, watch::channel(None).1);
        let restore = restore::Restore::load(&root);
        let links = crate::chat::Links::unserved();
        let mut here = Self::new(config, launcher, services, links, restore, runs);
        here.power = power::Power::unheld(&root);
        (here, dosi)
    }

    /// What Dosi's agent does.
    pub(super) async fn hear(&mut self) -> crate::dosi::Run {
        match self.dosi_runs.recv().await {
            Some(run) => run,
            None => std::future::pending().await,
        }
    }

    pub(super) const fn due(&self) -> Option<tokio::time::Instant> {
        None
    }

    pub(super) const fn talks(&self) -> bool {
        false
    }
}

/// What makes this the only host of its data, and lets clients in.
pub(super) struct Door {
    server: Option<LocalServer>,
    _lock: HostLock,
}

impl Door {
    pub(super) async fn close(&mut self) {
        if let Some(server) = self.server.take() {
            server.shutdown().await;
        }
    }
}

fn launcher(config: &Config) -> Arc<crate::agents::Launcher> {
    Arc::new(crate::agents::Launcher::load(
        &config.data_root,
        &config.home,
        &creation::shell(config),
    ))
}

fn dosi_engine(
    config: &Config,
    launcher: &Arc<crate::agents::Launcher>,
) -> (Dosi, mpsc::Receiver<crate::dosi::Run>) {
    crate::dosi::Engine::load(
        &config.data_root,
        &config.home,
        Arc::new(crate::dosi::Installed {
            launcher: Arc::clone(launcher),
            shell: creation::shell(config),
            home: config.home.clone(),
        }),
    )
}

/// Everything of a computer that starts before the first step of the runtime.
pub(super) async fn open(
    config: Config,
    network: &BackendClient,
    handle: &RuntimeHandle,
    clients: watch::Sender<usize>,
) -> Result<(Here, Dosi, Door)> {
    let root = config.data_root.clone();
    let lock = crate::local_host::lock_data_root(&root).await?;
    let launcher = launcher(&config);
    let notes = crate::agents::notes_folder(&root);
    if let Err(error) = crate::agents::write_notes(&notes) {
        tracing::warn!(%error, "the note for agents was not written");
    }
    if config.manages_home()
        && let Err(error) = crate::agents::mount_antigravity_plugin(&config.home, &notes, false)
    {
        tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
    }
    let restore = restore::Restore::load(&root);
    crate::canvas::close_left(&root).await;
    restore.keep_returning(&root).await;
    remove_files(crate::terminal::pictures_root(&root)).await;
    let (dosi, runs) = dosi_engine(&config, &launcher);
    let services = crate::canvas::CanvasServices::new(&root, config.isolated, network.owner());
    services.desktop.connect(network);
    let links = crate::chat::Links::serve(&root).await;
    if let Some(servers) = links.codex_servers() {
        launcher.serve_codex(servers);
    }
    let kind = config.host;
    let here = Here::new(config, launcher, services, links, restore, runs);
    network.answer_calls(calls::answering(handle, &here));
    let description = HostDescription {
        pid: std::process::id(),
        kind,
    };
    let server = crate::local_host::serve(handle.clone(), &lock, description, clients).await?;
    let door = Door {
        server: Some(server),
        _lock: lock,
    };
    Ok((here, dosi, door))
}

impl Runtime {
    /// Looks after everything here that no event announces.
    pub(super) fn tend_here(&mut self) {
        self.dosi.check_fresh();
        self.keep_dosi_canvas();
        self.publish_locals();
        self.retire_publications();
        self.remember_conversations();
        self.save_terminals(HashMap::new());
        self.check_mentions();
        self.tell_mentions();
        self.type_agent_changes();
        self.continue_restored();
        self.count_branches();
        self.follow_installs();
        self.tell_restart();
    }

    pub(super) fn catch_up_here(&mut self) {
        self.start_waiting_restores();
    }

    pub(super) fn heard_here(&mut self, run: crate::dosi::Run) {
        self.dosi.run(run);
    }

    pub(super) fn waits_here(&mut self, _session: &str, _wait: crate::terminal::Waiting) {}

    pub(super) fn talk_command(&mut self, _command: &Command) -> Result<()> {
        Err(Error::Invalid(
            "A computer has no talk with Dosi.".to_owned(),
        ))
    }

    pub(super) fn cloud_talk_ends(&mut self) {}

    pub(super) async fn close_here(&mut self, for_update: bool) {
        self.finish_meeting(false);
        self.dosi.shutdown();
        self.save_terminals(self.agent_lines().await);
        self.save_screens().await;
        self.stop_locals().await;
        self.here.links.shutdown().await;
        self.stop_dosi_canvas().await;
        self.here.launcher.release_all_quiet().await;
        let config = &self.here.config;
        if config.manages_home()
            && let Err(error) = crate::agents::unmount_antigravity_plugin(
                &config.home,
                &crate::agents::notes_folder(&config.data_root),
            )
        {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not removed");
        }
        self.here.services.close().await;
        crate::canvas::close_left(&config.data_root).await;
        remove_files(crate::terminal::pictures_root(&config.data_root)).await;
        self.here.restore.finish(for_update).await;
        self.here.dosi_shown.saved().await;
        self.here.look.saved().await;
        self.here.power.saved().await;
        self.here.launcher.saved().await;
    }

    /// Keeps session creation serialized with the bounded IPC reply. A failed write drops the
    /// sender and cancels the stop.
    pub(super) async fn told_to_end(
        &mut self,
        force: bool,
        update: bool,
        news: bool,
        reply: oneshot::Sender<Result<oneshot::Sender<()>>>,
    ) -> bool {
        if update && !force && news {
            self.postpone_restart();
        }
        if let Err(error) = self.allow_host_stop(force, update) {
            drop(reply.send(Err(error)));
            return false;
        }
        let (commit, written) = oneshot::channel();
        reply.send(Ok(commit)).is_ok() && written.await.is_ok()
    }

    /// Ends what belongs to the account that leaves. `next` signs in instead of it.
    pub(super) fn account_leaves_here(&mut self, next: Option<&String>) {
        self.here.services.desktop.revoke();
        self.finish_meeting(false);
        self.fail_meeting_requests(
            false,
            &Error::Stale.text().in_language(crate::text::language()),
        );
        if let Some(user) = next {
            self.here.terminals_owner = Some(user.clone());
        }
    }

    pub(super) fn account_comes_here(&mut self) {
        self.here.restart.retell();
        self.here.mentions.clear();
        for local in self.here.local.values_mut() {
            local.published = false;
            local.entry.shared_with.clear();
            local.entry.project_id = None;
            local.entry.project_name = None;
            local.entry.owner_user_id.clone_from(&self.scope.user);
            local.entry.host_device_id = None;
        }
        if let Some(canvas) = &mut self.here.dosi_canvas {
            canvas.published = false;
            canvas.entry.owner_user_id.clone_from(&self.scope.user);
            canvas.entry.host_device_id = None;
        }
        self.apply_wanted();
    }

    pub(super) fn hosts(&self, id: &Uuid) -> bool {
        self.here.local.contains_key(id)
    }

    pub(super) fn serves(&self, id: &Uuid) -> bool {
        let dosi = self.here.dosi_canvas.as_ref();
        self.hosts(id) || dosi.is_some_and(|dosi| dosi.id == *id)
    }

    pub(super) fn local_entry(&self, id: Uuid) -> Option<&SessionEntry> {
        self.here.local.get(&id).map(|local| &local.entry)
    }

    pub(super) fn local_entries(&self) -> impl Iterator<Item = &SessionEntry> {
        self.here.local.values().map(|local| &local.entry)
    }

    /// The names of the sessions that start here now.
    pub(super) fn starting_names(&self) -> impl Iterator<Item = &str> {
        self.here
            .creating
            .values()
            .filter_map(|command| match command {
                Command::CreateSession { name, .. } => Some(name.as_str()),
                _ => None,
            })
    }

    pub(super) fn before_listing(&mut self) {
        self.check_meeting_target();
        self.prune_mentions();
    }

    /// What follows here from a new list of all sessions.
    pub(super) fn listed_here(&mut self, entries: &[SessionEntry]) {
        for local in self.here.local.values() {
            local.tell_canvas_who_shares();
        }
        self.share_statuses();
        self.follow_agents(entries);
        self.sessions_changed_for_restart();
        self.tell_peers(entries);
        self.note_details(&self.session_details());
    }

    /// Takes over what the server lists of the sessions here.
    pub(super) fn server_listed(&mut self, remotes: &[RemoteSession]) {
        for remote in remotes {
            if let Some(local) = self
                .here
                .local
                .get_mut(&remote.id)
                .filter(|local| local.terminal.incarnation_id == remote.incarnation_id)
                && !self.publications.administering.contains(&remote.id)
                && !self.publications.publishing.contains(&remote.id)
            {
                local.entry.project_name = remote.project_name.clone().filter(|_| {
                    local.entry.project_id == remote.project_id.map(|id| id.to_string())
                });
                self.rename_here(remote.id, &remote.name);
            }
        }
    }

    /// Takes over what a command changed of a session here.
    pub(super) fn changed_here(&mut self, id: Uuid, command: &Command) {
        let Some(local) = self.here.local.get_mut(&id) else {
            return;
        };
        match command {
            Command::RenameSession { name, .. } => self.rename_here(id, name),
            Command::ShareSession { .. } => local.wanted = None,
            Command::AttachSession { project_id, .. } => {
                local.set_project(id, project_id.clone(), &mut self.here.mentions);
                local.wanted = None;
            }
            _ => {}
        }
    }

    pub(super) fn projects_listed(&mut self, present: &BTreeSet<String>) {
        self.here.mentions.retain_projects(present);
    }

    pub(super) fn closing_here(&mut self, id: Uuid) {
        if let Some(local) = self.here.local.get_mut(&id) {
            local.entry.status = SessionStatus::Closing;
        }
    }

    /// Events that only a computer adds to the state that an app starts with.
    pub(super) fn events_here(&self) -> Vec<Value> {
        vec![self.meeting_state()]
    }

    pub(super) fn note_sign_in(&mut self, command: &Command, origin: Origin) {
        if matches!(command, Command::Login { .. } | Command::FinishLogin { .. }) {
            self.here.sign_in_origin = Some(origin);
        }
    }

    /// How many sessions here would go to another account.
    pub(super) fn taken_by(&self, user: &str) -> usize {
        let owner = self.here.terminals_owner.as_deref();
        if self.here.sign_in_origin != Some(Origin::Command)
            || owner.is_none_or(|owner| owner == user)
        {
            return 0;
        }
        self.here
            .local
            .values()
            .filter(|local| local.comes_back())
            .count()
    }

    pub(super) fn may_start(&self, command: &Command) -> Result<()> {
        if self.started_by(command.request_id()) {
            Ok(())
        } else {
            self.can_start(command).map(drop)
        }
    }
}

/// The name of this device in a list of computers.
pub(super) fn own_name() -> Option<String> {
    Some(crate::network::host_label())
}

#[cfg(test)]
mod tests;
