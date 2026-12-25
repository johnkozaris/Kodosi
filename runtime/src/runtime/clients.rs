//! The apps, commands and devices that use the runtime, and how each of them hears from it.

use std::collections::{HashMap, hash_map::Entry};

use bytes::Bytes;
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};
use uuid::Uuid;

use super::{Origin, Scope};
use crate::{Error, Event, EventBody, Result};

const DIRECT_QUEUE: usize = 256;
pub(super) const MAX_ANSWERS: usize = 256;

/// Who uses the runtime: an app, a command, or another device of this person.
#[derive(Clone)]
pub(super) struct Client {
    pub(super) id: Uuid,
    pub(super) origin: Origin,
    /// Ends when the client leaves.
    pub(super) lifetime: CancellationToken,
}

impl Client {
    pub(super) fn new(origin: Origin) -> Self {
        Self {
            id: Uuid::now_v7(),
            origin,
            lifetime: CancellationToken::new(),
        }
    }

    pub(super) fn is_gone(&self) -> bool {
        self.lifetime.is_cancelled()
    }
}

/// What goes to one client alone.
#[derive(Debug)]
pub enum Direct {
    Event(Event),
    /// A frame of a pipe that it has open.
    Frame(Uuid, Bytes),
}

/// Who waits for the answer to a request.
struct Asker {
    client: Client,
    /// The app that records the meeting, when it has to give the answer.
    #[cfg(feature = "host")]
    recorder: Option<Uuid>,
}

pub(super) struct Clients {
    /// Reaches all of them. An event can name the only one that takes it.
    events: broadcast::Sender<Event>,
    known: HashMap<Uuid, Client>,
    leaving: FuturesUnordered<WaitForCancellationFutureOwned>,
    /// A queue of its own for each client that may miss nothing.
    direct: HashMap<Uuid, mpsc::Sender<Direct>>,
    askers: HashMap<String, Asker>,
}

impl Clients {
    pub(super) fn new(events: broadcast::Sender<Event>) -> Self {
        Self {
            events,
            known: HashMap::new(),
            leaving: FuturesUnordered::new(),
            direct: HashMap::new(),
            askers: HashMap::new(),
        }
    }

    pub(super) fn know(&mut self, client: &Client) {
        if let Entry::Vacant(new) = self.known.entry(client.id) {
            new.insert(client.clone());
            self.leaving.push(client.lifetime.clone().cancelled_owned());
        }
    }

    /// Waits until one of them leaves.
    pub(super) async fn left(&mut self) {
        if self.leaving.next().await.is_none() {
            std::future::pending().await
        }
    }

    pub(super) fn forget_left(&mut self) {
        self.known.retain(|_, client| !client.is_gone());
    }

    #[cfg(feature = "host")]
    pub(super) fn is_known(&self, id: Uuid) -> bool {
        self.known.contains_key(&id)
    }

    pub(super) fn is_app(&self, id: Uuid) -> bool {
        self.known
            .get(&id)
            .is_some_and(|client| client.origin == Origin::App)
    }

    pub(super) fn apps(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.known
            .iter()
            .filter(|(_, client)| client.origin == Origin::App && !client.is_gone())
            .map(|(id, _)| *id)
    }

    pub(super) fn listen(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub(super) fn listen_directly(&mut self, id: Uuid) -> mpsc::Receiver<Direct> {
        let (sender, receiver) = mpsc::channel(DIRECT_QUEUE);
        self.direct.retain(|_, sender| !sender.is_closed());
        self.direct.insert(id, sender);
        receiver
    }

    pub(super) fn send(&self, event: Event) {
        drop(self.events.send(event));
    }

    /// Only a client with a queue of its own gets this event.
    pub(super) fn send_directly(&self, event: Event) {
        if let Some(queue) = event.recipient.and_then(|id| self.direct.get(&id)) {
            drop(queue.try_send(Direct::Event(event)));
        }
    }

    pub(super) fn carrier(&self, client: Uuid) -> Result<Carrier> {
        let direct = self.direct.get(&client).ok_or(Error::Stale)?.clone();
        Ok(Carrier { direct, client })
    }

    pub(super) fn expect_answer(&mut self, request: &str, client: &Client) -> Result<()> {
        if self.askers.contains_key(request) {
            return Err(Error::Invalid(
                "That request is already in progress.".to_owned(),
            ));
        }
        let asked = self.askers.values();
        if asked.filter(|asker| asker.client.id == client.id).count() >= MAX_ANSWERS {
            return Err(Error::Busy);
        }
        self.askers.insert(
            request.to_owned(),
            Asker {
                client: client.clone(),
                #[cfg(feature = "host")]
                recorder: None,
            },
        );
        Ok(())
    }

    pub(super) fn awaits_answer(&self, request: &str) -> bool {
        self.askers.contains_key(request)
    }

    /// Who hears this about a request. The last answer ends the wait.
    pub(super) fn asker(&mut self, request: &str, last: bool) -> Option<Uuid> {
        let client = self.askers.get(request).map(|asker| asker.client.id);
        if last {
            self.askers.remove(request);
        }
        client
    }

    pub(super) fn forget_askers(&mut self) {
        self.askers.retain(|_, asker| !asker.client.is_gone());
    }

    #[cfg(feature = "host")]
    pub(super) fn answered_by(&mut self, request: &str, recorder: Uuid) -> Result<()> {
        self.askers
            .get_mut(request)
            .map(|asker| asker.recorder = Some(recorder))
            .ok_or(Error::Stale)
    }

    #[cfg(feature = "host")]
    pub(super) fn recorder(&self, request: &str) -> Option<Uuid> {
        self.askers.get(request)?.recorder
    }

    /// The requests that wait for an app that records.
    #[cfg(feature = "host")]
    pub(super) fn asked_of_recorders(&self) -> Vec<(String, Uuid)> {
        self.askers
            .iter()
            .filter_map(|(request, asker)| Some((request.clone(), asker.recorder?)))
            .collect()
    }
}

/// Brings what comes through a pipe to the one client that has it open. Each says whether the client
/// still takes it.
#[derive(Clone)]
pub(super) struct Carrier {
    direct: mpsc::Sender<Direct>,
    client: Uuid,
}

impl Carrier {
    pub(super) async fn send(&self, scope: &Scope, event: EventBody) -> bool {
        let mut event = Event::new(scope.user.clone(), scope.epoch, event);
        event.recipient = Some(self.client);
        self.direct.send(Direct::Event(event)).await.is_ok()
    }

    pub(super) async fn frame(&self, pipe: Uuid, frame: Bytes) -> bool {
        self.direct.send(Direct::Frame(pipe, frame)).await.is_ok()
    }
}
