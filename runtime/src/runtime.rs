//! The one task that owns the state of this device. Commands, reports of sessions, news of the
//! server and finished work reach it in turn, and only it changes that state. The modules below
//! each hold one part of it.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde_json::Value;
#[cfg(feature = "host")]
use tokio::sync::oneshot;
use tokio::{
    sync::{Semaphore, broadcast, mpsc, watch},
    task::JoinSet,
};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use uuid::Uuid;

use crate::{
    Command, Config, Error, Event, Result,
    network::{BackendClient, BackendConfig, BackendEvent, RemoteSession},
    protocol::SessionEntry,
    terminal::SessionChange,
};
use attention::Shown;
use backend::Publications;
use completion::Completion;
use events::Answer;
use handle::{COMMAND_CAPACITY, Consumer, MAX_QUEUED_INPUT_BYTES, Request};
use input::Inputs;
#[cfg(feature = "host")]
use local::{Local, remove_files};
use remotes::Starting;

mod account;
mod attention;
mod backend;
#[cfg(feature = "host")]
mod branch;
mod canvas;
mod catalog;
#[cfg(feature = "host")]
mod changes;
mod commands;
mod completion;
#[cfg(feature = "host")]
mod creation;
mod dosi;
#[cfg(feature = "host")]
mod dosi_canvas;
mod drafts;
mod entry;
mod events;
mod faces;
mod handle;
mod input;
#[cfg(feature = "host")]
mod local;
#[cfg(feature = "host")]
mod look;
#[cfg(feature = "host")]
mod meeting;
#[cfg(feature = "host")]
mod messages;
mod notes;
mod order;
mod pictures;
mod pipes;
#[cfg(feature = "host")]
mod power;
mod project_seen;
#[cfg(feature = "host")]
mod providers;
#[cfg(feature = "host")]
mod publish;
mod remote_views;
mod remotes;
#[cfg(feature = "host")]
mod restart;
#[cfg(feature = "host")]
mod restore;
pub(crate) mod saver;
mod session_change;
mod session_details;
mod sharing;
mod speech;
#[cfg(feature = "talk")]
mod talk;
mod target;
mod unread;
mod wake;

#[cfg(test)]
mod tests;

pub(crate) use commands::sharing_changed;
pub use handle::RuntimeHandle;
pub(crate) use sharing::Origin;
#[cfg(feature = "host")]
pub(crate) use {
    commands::{hosted_elsewhere, shared_with_project},
    publish::not_published,
};

type DosiMessage = crate::dosi::Message;

const MAX_SESSIONS: usize = 64;
const MAX_JOBS: usize = 64;

#[cfg(feature = "talk")]
pub use talk::{Input as TalkInput, Line as TalkLine};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    user: Option<String>,
    epoch: u64,
    network_generation: u64,
}

#[cfg(feature = "talk")]
async fn talk_message(talks: &mut talk::Talks) -> crate::talk::Message {
    talks.message().await
}

#[cfg(not(feature = "talk"))]
async fn talk_message() {
    std::future::pending::<()>().await;
}

struct Job {
    scope: Scope,
    completion: Completion,
}

struct Runtime {
    host: Option<crate::HostKind>,
    #[cfg(feature = "host")]
    config: Config,
    #[cfg(feature = "host")]
    launcher: Arc<crate::agents::Launcher>,
    #[cfg(feature = "host")]
    services: crate::canvas::CanvasServices,
    #[cfg(feature = "host")]
    links: crate::chat::Links,
    #[cfg(feature = "host")]
    dosi: crate::dosi::Engine,
    #[cfg(not(feature = "host"))]
    dosi: crate::dosi::Chat,
    #[cfg(feature = "host")]
    dosi_canvas: Option<Box<dosi_canvas::DosiCanvas>>,
    #[cfg(feature = "host")]
    meeting: Option<meeting::Active>,
    #[cfg(feature = "host")]
    dosi_shown: dosi_canvas::Kept,
    dosi_canvases_told: Option<Vec<SessionEntry>>,
    notes: crate::notes::Notebook,
    speech: speech::Speech,
    #[cfg(feature = "host")]
    recent: crate::folders::Recent,
    #[cfg(feature = "host")]
    restore: restore::Restore,
    #[cfg(feature = "host")]
    look: look::HostLook,
    #[cfg(feature = "host")]
    power: power::Power,
    #[cfg(feature = "host")]
    mentions: messages::Mentions,
    #[cfg(feature = "host")]
    agent_changes: changes::AgentChanges,
    #[cfg(feature = "host")]
    restart: restart::Restart,
    person: Option<String>,
    network: BackendClient,
    events: broadcast::Sender<Event>,
    scope: Scope,
    #[cfg(feature = "host")]
    local: HashMap<Uuid, Local>,
    #[cfg(feature = "host")]
    creating: HashMap<Uuid, Command>,
    listed: HashMap<Uuid, RemoteSession>,
    pipes: HashMap<Uuid, pipes::Kept>,
    messages: HashMap<String, pipes::Unanswered>,
    coming: pictures::Coming,
    direct: HashMap<Uuid, mpsc::Sender<Event>>,
    remotes: HashMap<Uuid, SessionEntry>,
    starting: HashMap<Uuid, Starting>,
    views: HashMap<Uuid, remote_views::View>,
    visible: HashMap<Uuid, Shown>,
    attention: attention::Attention,
    unread: unread::UnreadMarks,
    projects: project_seen::Projects,
    faces: faces::Faces,
    drafts: drafts::Drafts,
    order: order::Order,
    wakes: wake::Wakes,
    inputs: Inputs,
    details: session_details::Details,
    dosi_watch: dosi::Watch,
    #[cfg(feature = "host")]
    dosi_live: watch::Sender<u64>,
    #[cfg(feature = "talk")]
    talk: talk::Talks,
    link_connects: u64,
    next_reconnects: tokio::time::Instant,
    pausing: Option<CancellationToken>,
    online: bool,
    consumers: HashMap<Uuid, sharing::Joined>,
    leaving: FuturesUnordered<WaitForCancellationFutureOwned>,
    approvals: BTreeMap<Uuid, sharing::Approval>,
    lane: sharing::Lane,
    #[cfg(feature = "host")]
    terminals_owner: Option<String>,
    #[cfg(feature = "host")]
    sign_in_origin: Option<Origin>,
    publications: Publications,
    jobs: JoinSet<Job>,
    #[cfg(feature = "host")]
    cleanup: tokio_util::task::TaskTracker,
    changes: mpsc::Sender<SessionChange>,
    initializing: bool,
    auth_pending: bool,
    latest_auth: Option<Value>,
    cached_events: BTreeMap<String, Value>,
    catalog: std::sync::Mutex<catalog::Catalog>,
    answers: std::sync::Mutex<HashMap<String, Answer>>,
}

/// What starts beside the runtime and stays with it.
struct Parts {
    network: BackendClient,
    events: broadcast::Sender<Event>,
    changes: mpsc::Sender<SessionChange>,
    details: watch::Sender<u64>,
    #[cfg(not(feature = "host"))]
    dosi: crate::dosi::Chat,
    #[cfg(feature = "host")]
    dosi: crate::dosi::Engine,
    #[cfg(feature = "host")]
    dosi_live: watch::Sender<u64>,
    #[cfg(feature = "host")]
    launcher: Arc<crate::agents::Launcher>,
    #[cfg(feature = "host")]
    restore: restore::Restore,
    #[cfg(feature = "host")]
    links: crate::chat::Links,
    #[cfg(feature = "host")]
    services: crate::canvas::CanvasServices,
    #[cfg(feature = "talk")]
    talk: Arc<TalkLine>,
}

fn backend(config: &Config) -> Result<BackendClient> {
    Ok(BackendClient::new(BackendConfig {
        api_url: config.backend_url.clone(),
        issuer: config.oidc_issuer.clone(),
        client_id: config.oidc_client_id.clone(),
        scopes: config.oidc_scopes.clone(),
        data_root: config.data_root.clone(),
        secret_service: config.secret_service.clone(),
        isolated: config.isolated,
    })?)
}

#[cfg(feature = "host")]
fn launcher(config: &Config) -> Arc<crate::agents::Launcher> {
    Arc::new(crate::agents::Launcher::load(
        &config.data_root,
        &config.home,
        &creation::shell(config),
    ))
}

#[cfg(feature = "host")]
fn dosi_engine(
    config: &Config,
    launcher: &Arc<crate::agents::Launcher>,
) -> (crate::dosi::Engine, mpsc::Receiver<DosiMessage>) {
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

pub async fn start(config: Config) -> Result<RuntimeHandle> {
    let network = backend(&config)?;
    let network_events = network.events();
    let (commands, receiver) = mpsc::channel(COMMAND_CAPACITY);
    let (events, _) = broadcast::channel(256);
    let (changes, change_rx) = mpsc::channel(128);
    let (stopped, stopped_rx) = watch::channel(false);
    let (client_count, clients) = watch::channel(0);
    #[cfg_attr(
        not(feature = "host"),
        expect(unused_variables, reason = "a viewer answers no calls")
    )]
    let (details, details_heard) = watch::channel(0);
    #[cfg(feature = "host")]
    let (dosi_live, dosi_live_heard) = watch::channel(0);
    #[cfg(feature = "talk")]
    let talk = Arc::new(TalkLine::default());
    let handle = RuntimeHandle {
        commands,
        events: events.clone(),
        stopped: stopped_rx,
        clients,
        input_budget: Arc::new(Semaphore::new(MAX_QUEUED_INPUT_BYTES)),
        consumer: Arc::new(Consumer::new(Origin::App)),
        #[cfg(feature = "host")]
        details: details_heard,
        #[cfg(feature = "host")]
        dosi_live: dosi_live_heard,
        #[cfg(feature = "talk")]
        talk: Arc::clone(&talk),
    };
    #[cfg(feature = "host")]
    let host_lock = crate::local_host::lock_data_root(&config.data_root).await?;
    #[cfg(not(feature = "host"))]
    drop(client_count);
    #[cfg(feature = "host")]
    let launcher = launcher(&config);
    #[cfg(feature = "host")]
    {
        let notes = crate::agents::notes_folder(&config.data_root);
        if let Err(error) = crate::agents::write_notes(&notes) {
            tracing::warn!(%error, "the note for agents was not written");
        }
        if config.manages_home()
            && let Err(error) = crate::agents::mount_antigravity_plugin(&config.home, &notes, false)
        {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not linked");
        }
    }
    #[cfg(feature = "host")]
    let restore = restore::Restore::load(&config.data_root);
    #[cfg(feature = "host")]
    {
        crate::canvas::close_left(&config.data_root).await;
        restore.keep_returning(&config.data_root).await;
        remove_files(crate::terminal::pictures_root(&config.data_root)).await;
    }
    pictures::forget_all(&config.data_root).await;
    #[cfg(feature = "host")]
    let (dosi, dosi_messages) = dosi_engine(&config, &launcher);
    #[cfg(not(feature = "host"))]
    let (dosi, dosi_messages) = crate::dosi::Chat::load(&config.data_root);
    #[cfg(feature = "host")]
    let services =
        crate::canvas::CanvasServices::new(&config.data_root, config.isolated, network.owner());
    #[cfg(feature = "host")]
    services.desktop.connect(&network);
    #[cfg(feature = "host")]
    network.answer_calls(handle.command_client(Origin::Device).answering());
    #[cfg(feature = "host")]
    let links = crate::chat::Links::serve(&config.data_root).await;
    #[cfg(feature = "host")]
    if let Some(servers) = links.codex_servers() {
        launcher.serve_codex(servers);
    }
    let runtime = Runtime::new(
        config,
        Parts {
            network,
            events,
            changes,
            details,
            dosi,
            #[cfg(feature = "host")]
            dosi_live,
            #[cfg(feature = "host")]
            launcher,
            #[cfg(feature = "host")]
            restore,
            #[cfg(feature = "host")]
            links,
            #[cfg(feature = "host")]
            services,
            #[cfg(feature = "talk")]
            talk,
        },
    );
    #[cfg(feature = "host")]
    let server = crate::local_host::serve(
        handle.clone(),
        &host_lock,
        crate::local_host::HostDescription {
            pid: std::process::id(),
            kind: runtime.config.host,
        },
        client_count,
    )
    .await?;
    tokio::spawn(async move {
        #[cfg(feature = "host")]
        let _host_lock = host_lock;
        Box::pin(runtime.run(
            receiver,
            change_rx,
            network_events,
            dosi_messages,
            #[cfg(feature = "host")]
            Some(server),
        ))
        .await;
        let _ = stopped.send(true);
    });
    Ok(handle)
}

impl Runtime {
    fn new(config: Config, parts: Parts) -> Self {
        let root = &config.data_root;
        Self {
            host: cfg!(feature = "host").then_some(config.host),
            pipes: HashMap::new(),
            messages: HashMap::new(),
            coming: pictures::Coming::new(root),
            direct: HashMap::new(),
            #[cfg(feature = "host")]
            services: parts.services,
            #[cfg(feature = "host")]
            links: parts.links,
            #[cfg(feature = "host")]
            recent: crate::folders::Recent::load(root),
            #[cfg(feature = "host")]
            terminals_owner: parts.restore.owner(),
            #[cfg(feature = "host")]
            restore: parts.restore,
            #[cfg(feature = "host")]
            look: look::HostLook::load(root),
            #[cfg(feature = "host")]
            power: power::Power::load(root),
            #[cfg(feature = "host")]
            mentions: messages::Mentions::default(),
            #[cfg(feature = "host")]
            agent_changes: changes::AgentChanges::default(),
            #[cfg(feature = "host")]
            restart: restart::Restart::default(),
            person: None,
            #[cfg(feature = "host")]
            launcher: parts.launcher,
            dosi: parts.dosi,
            notes: crate::notes::Notebook::load(root, cfg!(feature = "host")),
            speech: speech::Speech::default(),
            scope: Scope {
                user: None,
                epoch: crate::identity::now_ms(),
                network_generation: parts.network.generation(),
            },
            network: parts.network,
            events: parts.events,
            #[cfg(feature = "host")]
            local: HashMap::new(),
            #[cfg(feature = "host")]
            creating: HashMap::new(),
            listed: HashMap::new(),
            remotes: HashMap::new(),
            starting: HashMap::new(),
            views: HashMap::new(),
            visible: HashMap::new(),
            attention: attention::Attention::default(),
            unread: unread::UnreadMarks::default(),
            projects: project_seen::Projects::load(root),
            faces: faces::Faces::load(root),
            drafts: drafts::Drafts::load(root),
            order: order::Order::load(root),
            wakes: wake::Wakes::load(root),
            inputs: Inputs::default(),
            details: session_details::Details::new(parts.details),
            #[cfg(feature = "host")]
            dosi_canvas: None,
            #[cfg(feature = "host")]
            meeting: None,
            #[cfg(feature = "host")]
            dosi_shown: dosi_canvas::Kept::load(root),
            dosi_canvases_told: None,
            dosi_watch: dosi::Watch::default(),
            #[cfg(feature = "host")]
            dosi_live: parts.dosi_live,
            #[cfg(feature = "talk")]
            talk: talk::Talks::new(parts.talk),
            link_connects: 0,
            next_reconnects: tokio::time::Instant::now(),
            pausing: None,
            online: true,
            consumers: HashMap::new(),
            leaving: FuturesUnordered::new(),
            approvals: BTreeMap::new(),
            lane: sharing::Lane::default(),
            #[cfg(feature = "host")]
            sign_in_origin: None,
            publications: Publications::default(),
            jobs: JoinSet::new(),
            #[cfg(feature = "host")]
            cleanup: tokio_util::task::TaskTracker::new(),
            changes: parts.changes,
            initializing: true,
            auth_pending: false,
            latest_auth: None,
            cached_events: BTreeMap::new(),
            catalog: std::sync::Mutex::default(),
            answers: std::sync::Mutex::default(),
            #[cfg(feature = "host")]
            config,
        }
    }

    fn in_scope(&self, scope: &Scope) -> bool {
        scope == &self.scope
            && scope.network_generation == self.network.generation()
            && scope.user == self.network.identity().map(|identity| identity.user_id)
    }

    fn job_capacity(&self) -> Result<()> {
        if self.jobs.len() < MAX_JOBS {
            Ok(())
        } else {
            tracing::warn!(
                jobs = MAX_JOBS,
                "every job of the host runs, so a step waits for none"
            );
            Err(Error::Busy)
        }
    }

    fn spawn(&mut self, future: impl Future<Output = Completion> + Send + 'static) {
        let scope = self.scope.clone();
        self.jobs.spawn(async move {
            Job {
                scope,
                completion: future.await,
            }
        });
    }

    fn catch_up(&mut self) {
        #[cfg(feature = "host")]
        self.start_waiting_restores();
        if self
            .drafts
            .due
            .is_some_and(|due| due <= tokio::time::Instant::now())
        {
            self.drafts.flush();
        }
        if self.faces.expire(tokio::time::Instant::now()) {
            self.publish_catalog();
        }
        self.prune_answers();
        self.expire_approvals();
        self.advance_lane();
        self.keep_pipes();
        self.expire_messages();
        self.expire_pictures();
        self.reconnect_views();
        self.publish_connection();
        self.attend();
        self.watch_details();
        self.watch_dosi();
        #[cfg(feature = "talk")]
        self.talk_tick();
        self.send_list(catalog::Catalog::take_due);
    }

    fn next_deadline(&self) -> Option<tokio::time::Instant> {
        let link = &self.network.inner.link;
        let offline = link
            .down_since()
            .filter(|_| self.online)
            .map(|since| since + crate::network::RECONNECT_WAIT);
        let watched = self.watched();
        let attention = self
            .attention
            .due(&watched, |id| self.streaming(id).is_some());
        [
            self.reconnect_due(),
            offline,
            attention,
            self.unread.due(&watched),
            self.projects.due(),
            self.pipes_due(),
            self.catalog().due(),
            self.faces.due(),
            self.drafts.due,
            self.approvals_due(),
            self.details_due(),
            self.dosi_due(),
            #[cfg(feature = "talk")]
            self.talk.due(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn run(
        mut self,
        mut requests: mpsc::Receiver<Request>,
        mut changes: mpsc::Receiver<SessionChange>,
        mut network_events: broadcast::Receiver<BackendEvent>,
        mut dosi_messages: mpsc::Receiver<DosiMessage>,
        #[cfg(feature = "host")] server: Option<crate::local_host::LocalServer>,
    ) {
        #[cfg_attr(
            not(feature = "host"),
            expect(unused_mut, reason = "only a host stops for an update")
        )]
        let mut for_update = false;
        let mut dosi_open = true;
        let mut sign_ins = self.network.hear_sign_ins();
        #[cfg(feature = "host")]
        self.keep_dosi_canvas();
        self.emit(self.ready_event());
        self.notes_account();
        let network = self.network.clone();
        self.spawn(async move {
            Completion::Initialized(network.initialize().await.map_err(Error::from))
        });
        let mut link = self.network.inner.link.ups_and_downs();
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut retry = tokio::time::interval(Duration::from_secs(5));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if self.synchronize_account().is_err() {
                break;
            }
            self.catch_up();
            let due = self.next_deadline();
            let background = self.network.inner.link.in_background();
            if let Some(at) = due
                && timer.deadline() != at
            {
                timer.as_mut().reset(at);
            }
            tokio::select! {
                request = requests.recv() => {
                    if self.synchronize_account().is_err() { break; }
                    match request {
                        None | Some(Request::Shutdown) => break,
                        #[cfg(feature = "host")]
                        Some(Request::StopHost { force, update, reply }) => {
                            if update && !force && (!changes.is_empty() || !network_events.is_empty() || !dosi_messages.is_empty()) {
                                self.postpone_restart();
                            }
                            if let Err(error) = self.allow_host_stop(force, update) {
                                drop(reply.send(Err(error)));
                                continue;
                            }
                            // Keep session creation serialized with the bounded IPC reply.
                            // A failed write drops the sender and cancels the stop.
                            let (commit, written) = oneshot::channel();
                            if reply.send(Ok(commit)).is_ok() && written.await.is_ok() {
                                for_update = update;
                                break;
                            }
                        }
                        Some(Request::Command { envelope, consumer, lifetime, origin }) => {
                            if !lifetime.is_cancelled() {
                                self.know_consumer(consumer, origin, &lifetime);
                                self.command(&envelope, consumer, lifetime, origin);
                            }
                        }
                        Some(Request::TerminalCommand { envelope, connection, reply }) => {
                            if envelope.account_epoch != self.scope.epoch || envelope.account_user_id != self.scope.user {
                                drop(reply.send(Err(Error::Stale)));
                            } else {
                                self.terminal_command(&envelope.command, connection, reply);
                            }
                        }
                        Some(request) => self.request(request),
                    }
                }
                change = changes.recv() => {
                    if let Some(change) = change { self.change(change); }
                }
                message = dosi_messages.recv(), if dosi_open => {
                    match message {
                        Some(message) => self.dosi_message(message),
                        None => dosi_open = false,
                    }
                }
                answer = self.notes.said() => self.notes_answer(answer),
                Some(message) = self.speech.receive() => self.speech_message(message),
                message = talk_message(
                    #[cfg(feature = "talk")]
                    &mut self.talk,
                ) => {
                    #[cfg(feature = "talk")]
                    self.talk_message(message);
                    #[cfg(not(feature = "talk"))]
                    let () = message;
                }
                event = network_events.recv() => {
                    match event {
                        Ok(event) => self.network_event(event),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let internal = || Uuid::now_v7().to_string();
                            for command in [Command::RefreshAuth { request_id: internal() }, Command::RefreshDevices { request_id: internal() }, Command::RefreshFriends { request_id: internal() }, Command::ListProjects { request_id: internal() }, Command::ListSessions { request_id: internal() }] {
                                self.refresh(command);
                            }
                        },
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                job = self.jobs.join_next(), if !self.jobs.is_empty() => {
                    match job {
                        Some(Ok(job)) => self.complete(job),
                        Some(Err(error)) => {
                            tracing::error!(%error, "runtime operation failed");
                        }
                        None => {},
                    }
                }
                Some(()) = self.leaving.next() => self.consumer_left(),
                Some(sign_in) = sign_ins.recv() => self.sign_in_asked(sign_in),
                Ok(()) = link.changed() => {}
                () = &mut timer, if due.is_some() => {}
                _ = retry.tick(), if !background => { #[cfg(feature = "host")] { self.dosi.check_fresh(); self.keep_dosi_canvas(); self.publish_locals(); self.retire_publications(); self.remember_conversations(); self.save_terminals(HashMap::new()); self.check_mentions(); self.tell_mentions(); self.type_agent_changes(); self.continue_restored(); self.count_branches(); self.follow_installs(); self.tell_restart(); } self.started_remotes(); self.ask_wakes(); }
            }
        }
        self.send_waiting_list();
        #[cfg(feature = "host")]
        if let Some(server) = server {
            server.shutdown().await;
        }
        requests.close();
        if tokio::time::timeout(Duration::from_secs(12), self.stop(for_update))
            .await
            .is_err()
        {
            tracing::warn!("runtime shutdown exceeded 12s; finishing exit");
        }
    }

    async fn stop(&mut self, _for_update: bool) {
        let notes = self.notes.shutdown();
        self.jobs.abort_all();
        while let Some(job) = self.jobs.join_next().await {
            #[cfg(feature = "host")]
            if let Ok(Job {
                completion:
                    Completion::Created {
                        result: Ok(started),
                        ..
                    },
                ..
            }) = job
            {
                drop(started);
            }
            #[cfg(not(feature = "host"))]
            drop(job);
        }
        self.views.clear();
        #[cfg(feature = "host")]
        {
            self.finish_meeting(false);
            self.dosi.shutdown();
        }
        #[cfg(feature = "host")]
        self.save_terminals(self.agent_lines().await);
        #[cfg(feature = "host")]
        self.save_screens().await;
        #[cfg(feature = "host")]
        self.stop_locals().await;
        #[cfg(feature = "host")]
        self.links.shutdown().await;
        #[cfg(feature = "host")]
        self.stop_dosi_canvas().await;
        #[cfg(feature = "host")]
        self.launcher.release_all_quiet().await;
        #[cfg(feature = "host")]
        if self.config.manages_home()
            && let Err(error) = crate::agents::unmount_antigravity_plugin(
                &self.config.home,
                &crate::agents::notes_folder(&self.config.data_root),
            )
        {
            tracing::warn!(%error, "Kodosi's plugin for Antigravity CLI was not removed");
        }
        #[cfg(feature = "host")]
        self.services.close().await;
        #[cfg(feature = "host")]
        crate::canvas::close_left(&self.config.data_root).await;
        #[cfg(feature = "host")]
        remove_files(crate::terminal::pictures_root(&self.config.data_root)).await;
        #[cfg(feature = "host")]
        self.restore.finish(_for_update).await;
        #[cfg(feature = "host")]
        self.dosi_shown.saved().await;
        #[cfg(feature = "host")]
        self.look.saved().await;
        #[cfg(feature = "host")]
        self.power.saved().await;
        #[cfg(feature = "host")]
        self.launcher.saved().await;
        self.projects.seen.saved().await;
        self.faces.saved().await;
        self.drafts.saved().await;
        self.order.saved().await;
        self.wakes.saved().await;
        notes.await;
        self.network.shutdown().await;
    }
}
