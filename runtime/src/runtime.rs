//! The one task that owns the state of this device. Commands, reports of sessions, news of the
//! server and finished work reach it in turn, and only it changes that state. The modules below
//! each hold one part of it.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::Arc,
    time::Duration,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use serde_json::Value;
#[cfg(feature = "host")]
use tokio::sync::oneshot;
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use uuid::Uuid;

use crate::{
    Command, Config, Error, Event, Result,
    network::{BackendClient, BackendConfig, BackendEvent, RemoteSession},
    protocol::SessionEntry,
    steps::{Jobs, Step},
    terminal::SessionChange,
};
use attention::Shown;
use backend::Publications;
use events::Answer;
use handle::{COMMAND_CAPACITY, Consumer};
use input::Inputs;
use remotes::Starting;

// What a device has for itself: the sessions of a computer, or the talk of a phone.
#[cfg(feature = "host")]
use computer as here;
#[cfg(feature = "phone")]
use phone as here;

mod account;
mod asking;
mod attention;
mod backend;
mod canvas;
mod catalog;
mod commands;
#[cfg(feature = "host")]
mod computer;
mod dosi;
mod drafts;
mod entry;
mod events;
mod faces;
mod handle;
mod input;
mod notes;
mod order;
#[cfg(feature = "phone")]
mod phone;
mod pictures;
mod pipes;
mod project_seen;
mod remote_views;
mod remotes;
pub(crate) mod saver;
mod session_change;
mod session_details;
mod sharing;
mod speech;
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
    here::not_published,
};

type DosiMessage = crate::dosi::Message;

const MAX_SESSIONS: usize = 64;
const MAX_JOBS: usize = 64;

#[cfg(feature = "phone")]
pub use here::{TalkInput, TalkLine};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Scope {
    user: Option<String>,
    epoch: u64,
    network_generation: u64,
}

struct Runtime {
    host: Option<crate::HostKind>,
    here: here::Here,
    dosi: here::Dosi,
    dosi_canvases_told: Option<Vec<SessionEntry>>,
    notes: crate::notes::Notebook,
    speech: speech::Speech,
    person: Option<String>,
    network: BackendClient,
    events: broadcast::Sender<Event>,
    scope: Scope,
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
    link_connects: u64,
    next_reconnects: tokio::time::Instant,
    pausing: Option<CancellationToken>,
    online: bool,
    consumers: HashMap<Uuid, sharing::Joined>,
    leaving: FuturesUnordered<WaitForCancellationFutureOwned>,
    approvals: BTreeMap<Uuid, sharing::Approval>,
    lane: sharing::Lane,
    publications: Publications,
    jobs: Jobs<Self>,
    ending: Option<Ending>,
    changes: mpsc::Sender<SessionChange>,
    initializing: bool,
    auth_pending: bool,
    latest_auth: Option<Value>,
    cached_events: BTreeMap<String, Value>,
    catalog: std::sync::Mutex<catalog::Catalog>,
    answers: std::sync::Mutex<HashMap<String, Answer>>,
}

/// How the runtime ends after the step that it is in.
enum Ending {
    Now,
    /// Ends once the one who asked was told that it does.
    #[cfg(feature = "host")]
    Asked {
        force: bool,
        update: bool,
        reply: oneshot::Sender<Result<oneshot::Sender<()>>>,
    },
}

/// What starts beside the runtime and stays with it.
struct Parts {
    network: BackendClient,
    events: broadcast::Sender<Event>,
    changes: mpsc::Sender<SessionChange>,
    here: here::Here,
    dosi: here::Dosi,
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

pub async fn start(config: Config) -> Result<RuntimeHandle> {
    let network = backend(&config)?;
    let network_events = network.events();
    let (steps, receiver) = mpsc::channel(COMMAND_CAPACITY);
    let (events, _) = broadcast::channel(256);
    let (changes, change_rx) = mpsc::channel(128);
    let (stopped, stopped_rx) = watch::channel(false);
    let (client_count, clients) = watch::channel(0);
    let handle = RuntimeHandle {
        steps,
        events: events.clone(),
        stopped: stopped_rx,
        clients,
        input_budget: Arc::new(Semaphore::new(crate::terminal::MOST_WAITING_INPUT)),
        consumer: Arc::new(Consumer::new(Origin::App)),
        #[cfg(feature = "phone")]
        talk: Arc::default(),
    };
    let (root, host) = (config.data_root.clone(), config.host);
    let (here, dosi, dosi_messages, door) =
        here::open(config, &network, &handle, client_count).await?;
    pictures::forget_all(&root).await;
    let parts = Parts {
        network,
        events,
        changes,
        here,
        dosi,
    };
    let runtime = Runtime::new(&root, host, parts);
    tokio::spawn(async move {
        Box::pin(runtime.run(
            receiver,
            change_rx,
            network_events,
            dosi_messages,
            Some(door),
        ))
        .await;
        let _ = stopped.send(true);
    });
    Ok(handle)
}

impl Runtime {
    fn new(root: &Path, host: crate::HostKind, parts: Parts) -> Self {
        Self {
            host: cfg!(feature = "host").then_some(host),
            here: parts.here,
            dosi: parts.dosi,
            pipes: HashMap::new(),
            messages: HashMap::new(),
            coming: pictures::Coming::new(root),
            direct: HashMap::new(),
            person: None,
            notes: crate::notes::Notebook::load(root, cfg!(feature = "host")),
            speech: speech::Speech::default(),
            scope: Scope {
                user: None,
                epoch: crate::identity::now_ms(),
                network_generation: parts.network.generation(),
            },
            network: parts.network,
            events: parts.events,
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
            details: session_details::Details::default(),
            dosi_canvases_told: None,
            dosi_watch: dosi::Watch::default(),
            link_connects: 0,
            next_reconnects: tokio::time::Instant::now(),
            pausing: None,
            online: true,
            consumers: HashMap::new(),
            leaving: FuturesUnordered::new(),
            approvals: BTreeMap::new(),
            lane: sharing::Lane::default(),
            publications: Publications::default(),
            jobs: Jobs::default(),
            ending: None,
            changes: parts.changes,
            initializing: true,
            auth_pending: false,
            latest_auth: None,
            cached_events: BTreeMap::new(),
            catalog: std::sync::Mutex::default(),
            answers: std::sync::Mutex::default(),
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

    /// Runs `work` beside this task, and then `after` with what came of it. The last argument says
    /// whether the same person still uses the runtime as when the work started.
    fn spawn<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = T> + Send + 'static,
        after: impl FnOnce(&mut Self, T, bool) + Send + 'static,
    ) {
        let scope = self.scope.clone();
        self.jobs.start(work, move |runtime: &mut Self, result| {
            if runtime.synchronize_account().is_ok() {
                let current = runtime.in_scope(&scope);
                after(runtime, result, current);
            }
        });
    }

    /// Like `spawn`, for work that only concerns the person who uses the runtime now.
    fn spawn_for_person<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = T> + Send + 'static,
        after: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        self.spawn(work, move |runtime, result, current| {
            if current {
                after(runtime, result);
            }
        });
    }

    /// Runs `work` for a command. `after` answers it, or a failure does.
    fn spawn_for<T: Send + 'static>(
        &mut self,
        command: &Command,
        work: impl Future<Output = Result<T>> + Send + 'static,
        after: impl FnOnce(&mut Self, &Command, T) -> Result<()> + Send + 'static,
    ) {
        let command = command.clone();
        self.spawn(work, move |runtime, result, current| {
            let result = if current { result } else { Err(Error::Stale) };
            if let Err(error) = result.and_then(|done| after(runtime, &command, done)) {
                runtime.error(&command, &error);
            }
        });
    }

    fn catch_up(&mut self) {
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
        self.catch_up_here();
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
            self.here.due(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn run(
        mut self,
        mut steps: mpsc::Receiver<Step<Self>>,
        mut changes: mpsc::Receiver<SessionChange>,
        mut network_events: broadcast::Receiver<BackendEvent>,
        mut dosi_messages: mpsc::Receiver<DosiMessage>,
        mut door: Option<here::Door>,
    ) {
        let mut dosi_open = true;
        let mut sign_ins = self.network.hear_sign_ins();
        self.keep_dosi_canvas();
        self.emit(self.ready_event());
        self.notes_account();
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.spawn(
            async move { network.initialize().await.map_err(Error::from) },
            move |runtime, result, _| runtime.initialized(result, generation),
        );
        let mut link = self.network.inner.link.ups_and_downs();
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut retry = tokio::time::interval(Duration::from_secs(5));
        retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let for_update = loop {
            match self.ending.take() {
                None => {}
                Some(Ending::Now) => break false,
                #[cfg(feature = "host")]
                Some(Ending::Asked {
                    force,
                    update,
                    reply,
                }) => {
                    let news = !changes.is_empty()
                        || !network_events.is_empty()
                        || !dosi_messages.is_empty();
                    if self.told_to_end(force, update, news, reply).await {
                        break update;
                    }
                }
            }
            if self.synchronize_account().is_err() {
                break false;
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
                step = steps.recv() => {
                    let Some(step) = step else { break false };
                    if self.synchronize_account().is_err() { break false; }
                    step(&mut self);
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
                heard = self.here.hear() => self.heard_here(heard),
                event = network_events.recv() => {
                    match event {
                        Ok(event) => self.network_event(event),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            let internal = || Uuid::now_v7().to_string();
                            for command in [Command::RefreshAuth { request_id: internal() }, Command::RefreshDevices { request_id: internal() }, Command::RefreshFriends { request_id: internal() }, Command::ListProjects { request_id: internal() }, Command::ListSessions { request_id: internal() }] {
                                self.refresh(command);
                            }
                        },
                        Err(broadcast::error::RecvError::Closed) => break false,
                    }
                }
                step = self.jobs.next() => step(&mut self),
                Some(()) = self.leaving.next() => self.consumer_left(),
                Some(sign_in) = sign_ins.recv() => self.sign_in_asked(sign_in),
                Ok(()) = link.changed() => {}
                () = &mut timer, if due.is_some() => {}
                _ = retry.tick(), if !background => { self.tend_here(); self.started_remotes(); self.ask_wakes(); }
            }
        };
        self.send_waiting_list();
        if let Some(door) = &mut door {
            door.close().await;
        }
        steps.close();
        if tokio::time::timeout(Duration::from_secs(12), self.stop(for_update))
            .await
            .is_err()
        {
            tracing::warn!("runtime shutdown exceeded 12s; finishing exit");
        }
    }

    fn initialized(&mut self, result: Result<()>, generation: u64) {
        self.initializing = false;
        self.emit(self.auth_event());
        if generation == self.network.generation()
            && let Err(error) = result
            && !matches!(error, Error::Stale)
        {
            tracing::warn!(%error, "the account did not start");
        }
        self.publish_locals();
    }

    async fn stop(&mut self, for_update: bool) {
        let notes = self.notes.shutdown();
        self.jobs.shutdown().await;
        self.views.clear();
        self.close_here(for_update).await;
        self.projects.seen.saved().await;
        self.faces.saved().await;
        self.drafts.saved().await;
        self.order.saved().await;
        self.wakes.saved().await;
        notes.await;
        self.network.shutdown().await;
    }
}
