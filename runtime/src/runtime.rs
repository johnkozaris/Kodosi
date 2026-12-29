//! The one task that owns the state of this device. Commands, reports of sessions, news of the
//! server and finished work reach it in turn, and only it changes that state. The modules below
//! each hold one part of it.

use std::{path::Path, sync::Arc, time::Duration};

#[cfg(feature = "host")]
use tokio::sync::oneshot;
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::{
    Command, Config, Error, Event, Result,
    network::{self, BackendClient, BackendConfig, BackendEvent},
    steps::{Jobs, Step},
    terminal::SessionChange,
};
use clients::{Client, Clients};
use handle::Lease;
pub use handle::WAITING_COMMANDS;
use sessions::{input::Inputs, publications::Publications, remotes::Remotes};

// What a device has for itself: the sessions of a computer, or the talk of a phone.
#[cfg(feature = "host")]
use computer as here;
#[cfg(feature = "phone")]
use phone as here;

mod asking;
mod backend;
mod clients;
mod commands;
#[cfg(feature = "host")]
mod computer;
mod events;
mod handle;
mod lists;
mod person;
#[cfg(feature = "phone")]
mod phone;
mod pipes;
mod sessions;
mod sharing;

#[cfg(test)]
mod tests;

pub use clients::Direct;
pub use handle::RuntimeHandle;
pub(crate) use sharing::Origin;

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

/// Each part keeps its own data and its own rules. The runtime connects them: it takes what comes
/// in, lets the parts change, and tells who has to know.
struct Runtime {
    // The connections that all of it stands on.
    network: BackendClient,
    told: mpsc::UnboundedReceiver<BackendEvent>,
    jobs: Jobs<Self>,
    changes: mpsc::Sender<SessionChange>,

    // Who uses it, and what they have open.
    host: Option<crate::HostKind>,
    clients: Clients,
    sharing: sharing::Sharing,
    pipes: pipes::Pipes,
    lists: lists::Lists,

    // The sessions of this computer and of others.
    here: here::Here,
    remotes: Remotes,
    views: sessions::views::Views,
    publications: Publications,
    details: sessions::details::Details,
    inputs: Inputs,

    // How the sessions stand in the list, and what in them calls for the person.
    catalog: sessions::catalog::Catalog,
    order: sessions::order::Order,
    faces: sessions::faces::Faces,
    drafts: sessions::drafts::Drafts,
    attention: sessions::attention::Attention,
    unread: sessions::unread::UnreadMarks,

    // The person who is signed in, and what is theirs.
    scope: Scope,
    sign_in: person::sign_in::SignIn,
    online: bool,
    wakes: person::wake::Wakes,
    projects: person::projects::Projects,
    notes: crate::notes::Notebook,
    asks: person::notes::asks::Asks,
    note_targets: person::notes::targets::Targets,
    speech: person::speech::Speech,
    dosi: here::Dosi,
    dosi_watch: person::dosi::Watch,
    dosi_told: person::dosi::Told,
    /// The other computer that the person picked for Dosi.
    dosi_picked: Option<String>,

    // How it rests and ends.
    pausing: Option<CancellationToken>,
    ending: Option<Ending>,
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
    told: mpsc::UnboundedReceiver<BackendEvent>,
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
    let told = network.events();
    let (steps, receiver) = mpsc::channel(WAITING_COMMANDS);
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
        client: Arc::new(Lease(Client::new(Origin::App))),
        #[cfg(feature = "phone")]
        talk: Arc::default(),
    };
    let (root, host) = (config.data_root.clone(), config.host);
    let (here, dosi, door) = here::open(config, &network, &handle, client_count).await?;
    pipes::forget_pictures(&root).await;
    let parts = Parts {
        network,
        told,
        events,
        changes,
        here,
        dosi,
    };
    let runtime = Runtime::new(&root, host, parts);
    tokio::spawn(async move {
        Box::pin(runtime.run(receiver, change_rx, Some(door))).await;
        let _ = stopped.send(true);
    });
    Ok(handle)
}

impl Runtime {
    fn new(root: &Path, host: crate::HostKind, parts: Parts) -> Self {
        Self {
            scope: Scope {
                user: None,
                epoch: crate::clock::now_ms(),
                network_generation: parts.network.generation(),
            },
            network: parts.network,
            told: parts.told,
            jobs: Jobs::default(),
            changes: parts.changes,
            host: cfg!(feature = "host").then_some(host),
            clients: Clients::new(parts.events),
            sharing: sharing::Sharing::default(),
            pipes: pipes::Pipes::new(root),
            lists: lists::Lists::default(),
            here: parts.here,
            remotes: Remotes::default(),
            views: sessions::views::Views::new(),
            publications: Publications::default(),
            details: sessions::details::Details::default(),
            inputs: Inputs::default(),
            catalog: sessions::catalog::Catalog::default(),
            order: sessions::order::Order::load(root),
            faces: sessions::faces::Faces::load(root),
            drafts: sessions::drafts::Drafts::load(root),
            attention: sessions::attention::Attention::default(),
            unread: sessions::unread::UnreadMarks::default(),
            sign_in: person::sign_in::SignIn::default(),
            online: true,
            wakes: person::wake::Wakes::load(root),
            projects: person::projects::Projects::load(root),
            notes: crate::notes::Notebook::load(root, cfg!(feature = "host")),
            asks: person::notes::asks::Asks::default(),
            note_targets: person::notes::targets::Targets::default(),
            speech: person::speech::Speech::default(),
            dosi: parts.dosi,
            dosi_watch: person::dosi::Watch::default(),
            dosi_told: person::dosi::Told::default(),
            dosi_picked: None,
            pausing: None,
            ending: None,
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

    /// Like `spawn_for_person`, for a question to the server. It goes out with the sign-in of now, or not
    /// at all.
    fn ask_server<T: Send + 'static, F>(
        &mut self,
        ask: impl FnOnce(BackendClient) -> F + Send + 'static,
        after: impl FnOnce(&mut Self, network::Result<T>) + Send + 'static,
    ) where
        F: Future<Output = network::Result<T>> + Send,
    {
        let (network, generation) = (self.network.clone(), self.scope.network_generation);
        let asking = async move {
            (network.generation() == generation).ok_or(network::Error::Stale)?;
            ask(network).await
        };
        self.spawn_for_person(asking, after);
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
        self.tell_account();
        self.tend_requests();
        let now = tokio::time::Instant::now();
        if self.drafts.due().is_some_and(|due| due <= now) {
            self.drafts.flush();
        }
        if self.faces.expire(tokio::time::Instant::now()) {
            self.publish_catalog();
        }
        self.clients.forget_askers();
        self.views.forget_shown();
        self.expire_approvals();
        self.advance_lane();
        self.keep_pipes();
        self.tend_outbox();
        self.tend_asks();
        self.expire_pictures();
        if self.views.losses_turned() {
            self.publish_catalog();
        }
        self.reconnect_views();
        self.publish_connection();
        self.follow_completeness();
        self.attend();
        self.watch_details();
        self.watch_dosi();
        self.catch_up_here();
        self.tend_dosi();
        if self.catalog.is_outdated(tokio::time::Instant::now()) {
            self.publish_catalog();
        }
        self.send_list(sessions::catalog::Catalog::take_due);
    }

    fn next_deadline(&self) -> Option<tokio::time::Instant> {
        let link = self.network.link();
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
            self.views.loss_due(),
            offline,
            attention,
            self.unread.due(&watched),
            self.projects.marks.due(&self.looked_projects()),
            self.pipes.due(),
            self.asks.due(),
            self.catalog.due(),
            self.faces.due(),
            self.drafts.due(),
            self.sharing.due(),
            self.sign_in.due(),
            self.details_due(),
            self.dosi_due(),
            self.dosi.due(),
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
        mut door: Option<here::Door>,
    ) {
        let mut sign_ins = self.network.hear_sign_ins();
        self.emit(self.ready_event());
        self.notes_account();
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.spawn(
            async move { network.initialize().await.map_err(Error::from) },
            move |runtime, result, _| runtime.initialized(result, generation),
        );
        let mut link = self.network.link().ups_and_downs();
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
                    let news = !changes.is_empty() || !self.told.is_empty();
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
            let background = self.network.link().in_background();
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
                answer = self.notes.said() => self.notes_answer(answer),
                (stream, frame) = self.speech.next() => self.speech_frame(stream, frame),
                #[cfg(feature = "host")]
                () = self.here.hear_agents(&mut self.dosi) => {}
                #[cfg(feature = "phone")]
                Some(()) = self.here.hear_talk() => {}
                event = self.told.recv() => {
                    let Some(event) = event else { break false };
                    self.network_event(event);
                }
                step = self.jobs.next() => step(&mut self),
                () = self.clients.left() => self.client_left(),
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
        self.views.close();
        self.close_here(for_update).await;
        self.projects.seen.saved().await;
        self.faces.saved().await;
        self.drafts.saved().await;
        self.order.saved().await;
        self.wakes.saved().await;
        self.asks.saved().await;
        notes.await;
        self.network.shutdown().await;
    }
}
