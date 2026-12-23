//! What only a computer has: the sessions that run on it, and everything around them. The rest of
//! the runtime reaches it through the functions here. `phone.rs` has the same functions for a
//! device that runs no sessions.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use tokio::sync::{oneshot, watch};
use uuid::Uuid;

use super::{Client, MAX_JOBS, MAX_SESSIONS, Origin, Runtime, RuntimeHandle, entry, saver, target};
use crate::{
    Command, Config, Error, EventBody, Result,
    dosi::Chat,
    local_host::{HostDescription, HostLock, LocalServer},
    network::{BackendClient, RemoteSession},
    protocol::SessionEntry,
    steps::Step,
};
use local::{Local, remove_files};

mod agents;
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

pub(super) type Dosi = crate::dosi::Engine;

/// The state of a computer's part.
pub(super) struct Here {
    pub(super) config: Config,
    pub(super) launcher: Arc<crate::agents::Launcher>,
    agents_news: watch::Receiver<u64>,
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
    ) -> Self {
        let root = &config.data_root;
        Self {
            agents_news: launcher.listen(),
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
        let dosi = dosi_engine(&config, &launcher);
        let services = crate::canvas::CanvasServices::new(&root, true, watch::channel(None).1);
        let restore = restore::Restore::load(&root);
        let links = crate::chat::Links::unserved();
        let mut here = Self::new(config, launcher, services, links, restore);
        here.power = power::Power::unheld(&root);
        (here, dosi)
    }

    /// What Dosi's agent does, and what is new of the agents here.
    pub(super) async fn hear(&mut self, dosi: &mut Dosi) -> Step<Dosi> {
        tokio::select! {
            step = dosi.next() => step,
            Ok(()) = self.agents_news.changed() => {
                self.power.installs(self.launcher.sets_up());
                let catalog = self.launcher.last_catalog();
                Box::new(move |dosi| {
                    if let Some(catalog) = catalog {
                        dosi.learn(&catalog);
                    }
                })
            }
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
        config.manages_home(),
    ))
}

fn dosi_engine(config: &Config, launcher: &Arc<crate::agents::Launcher>) -> Dosi {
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
    launcher.settle_in();
    let restore = restore::Restore::load(&root);
    crate::canvas::close_left(&root).await;
    restore.keep_returning(&root).await;
    remove_files(crate::terminal::pictures_root(&root)).await;
    let dosi = dosi_engine(&config, &launcher);
    let services = crate::canvas::CanvasServices::new(&root, config.isolated, network.owner());
    services.desktop.connect(network);
    let links = crate::chat::Links::serve(&root).await;
    if let Some(servers) = links.codex_servers() {
        launcher.serve_codex(servers);
    }
    let kind = config.host;
    let here = Here::new(config, launcher, services, links, restore);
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

impl Here {
    pub(super) fn hosts(&self, id: &Uuid) -> bool {
        self.local.contains_key(id)
    }

    pub(super) fn serves(&self, id: &Uuid) -> bool {
        let dosi = self.dosi_canvas.as_ref();
        self.hosts(id) || dosi.is_some_and(|dosi| dosi.id == *id)
    }

    /// The run of a session here.
    pub(super) fn run(&self, id: Uuid) -> Option<Uuid> {
        let local = self.local.get(&id)?;
        Some(local.terminal.incarnation_id)
    }

    /// The names of the sessions that run or start here.
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        let start = self.creating.values();
        let starting = start.filter_map(|command| match command {
            Command::CreateSession { name, .. } => Some(name.as_str()),
            _ => None,
        });
        let run = self.local.values().map(|local| local.name.as_str());
        run.chain(starting)
    }

    pub(super) fn projects_listed(&mut self, present: &BTreeSet<String>) {
        self.mentions.retain_projects(present);
    }

    pub(super) fn closing(&mut self, id: Uuid) {
        if let Some(local) = self.local.get_mut(&id) {
            local.closing = true;
        }
    }

    pub(super) fn note_sign_in(&mut self, command: &Command, origin: Origin) {
        if matches!(command, Command::Login { .. } | Command::FinishLogin { .. }) {
            self.sign_in_origin = Some(origin);
        }
    }

    /// How many sessions here would go to another account.
    pub(super) fn taken_by(&self, user: &str) -> usize {
        let owner = self.terminals_owner.as_deref();
        if self.sign_in_origin != Some(Origin::Command) || owner.is_none_or(|owner| owner == user) {
            return 0;
        }
        self.local
            .values()
            .filter(|local| local.comes_back())
            .count()
    }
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
        self.tell_restart();
    }

    pub(super) fn catch_up_here(&mut self) {
        self.start_waiting_restores();
    }

    pub(super) fn heard_here(&mut self, step: Step<Dosi>) {
        step(&mut self.dosi);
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
        self.save_terminals(self.here.agent_lines().await);
        self.here.save_screens().await;
        self.stop_locals().await;
        self.here.links.shutdown().await;
        self.here.stop_dosi_canvas().await;
        self.here.launcher.clear_up().await;
        self.here.services.close().await;
        let config = &self.here.config;
        crate::canvas::close_left(&config.data_root).await;
        remove_files(crate::terminal::pictures_root(&config.data_root)).await;
        self.here.restore.finish(for_update).await;
        self.here.dosi_shown.saved().await;
        self.here.look.saved().await;
        self.here.power.saved().await;
        self.here.launcher.saved().await;
        self.here.recent.saved().await;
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
        // After a sign-in that ended by itself, the same person finds everything as before.
        if self.network.ended().is_some() {
            for local in self.here.local.values_mut() {
                local.wanted = local.sharing(self.scope.user.as_deref());
            }
        }
    }

    pub(super) fn account_comes_here(&mut self) {
        self.here.restart.retell();
        self.here.mentions.clear();
        for local in self.here.local.values_mut() {
            local.published = false;
            local.access = local::Access::default();
        }
        if let Some(canvas) = &mut self.here.dosi_canvas {
            canvas.published = false;
        }
        self.apply_wanted();
    }

    pub(super) fn local_entry(&self, id: Uuid) -> Option<SessionEntry> {
        let device = self.network.identity().map(|identity| identity.device_id);
        let local = self.here.local.get(&id)?;
        Some(local.entry(id, self.scope.user.as_deref(), device.as_deref()))
    }

    pub(super) fn local_entries(&self) -> impl Iterator<Item = SessionEntry> {
        let owner = self.scope.user.as_deref();
        let device = self.network.identity().map(|identity| identity.device_id);
        let locals = self.here.local.iter();
        locals.map(move |(id, local)| local.entry(*id, owner, device.as_deref()))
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
        self.here.follow_agents(entries);
        self.sessions_changed_for_restart();
        self.here.tell_peers(entries);
        self.here.note_details(&terminal::details(entries));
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
                let project = remote.project_id.map(|id| id.to_string());
                let name = remote.project_name.clone();
                local.access.project_name = name.filter(|_| local.access.project == project);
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

    /// Events that only a computer adds to the state that an app starts with.
    pub(super) fn events_here(&self) -> impl Iterator<Item = EventBody> {
        std::iter::once(self.here.meeting_state())
    }

    pub(super) fn may_start(&self, command: &Command) -> Result<()> {
        if self.here.started_by(command.request_id()) {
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
