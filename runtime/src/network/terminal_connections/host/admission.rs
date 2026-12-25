//! Who may view a session of this computer, and for how long.

use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use reqwest::Method;
use tokio::{sync::broadcast, task::JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    super::{
        link::{HostEvent, Hosted, Visitor},
        route::{OtherEnd, Role, Route},
        wire::Accept,
    },
    Controller, Publication, Sharing, Stream, ask,
    typed::Typed,
};
use crate::network::{
    BackendClient, Backoff, Error, Result, TerminalStatus,
    http::Credentials,
    terminal_connections::{
        CONTROL_TIMEOUT, STABLE_CONNECTION, TRUST_CHECK,
        channel::Channel,
        route::Finder,
        traffic::{
            HostRequest, PublicationOutput, PublishedFrame, PublishedStatus, TerminalControl,
        },
        wire::Frame,
    },
    wire::{Refuse, SessionDto},
};

pub(super) const VIEWERS: usize = crate::limits::TERMINAL_VIEWERS_MOST;
const STATUS_SPACING: Duration = Duration::from_secs(1);

/// Checks who may view a session, with the account that this computer uses now.
pub(super) struct Admission {
    pub(super) network: BackendClient,
    pub(super) publication: Arc<Publication>,
    pub(super) credentials: Credentials,
}

#[derive(Clone)]
pub(super) struct Admitted {
    pub(super) user: String,
    pub(super) device: String,
    pub(super) key: Vec<u8>,
    pub(super) cancel: CancellationToken,
}

pub(super) type Viewers = Arc<std::sync::Mutex<BTreeMap<Uuid, Admitted>>>;

// Identity lookup can yield. Reserve against the access we checked, and release only
// a seat this attempt actually acquired. A rejected duplicate must not evict the original.
pub(super) struct Seat {
    pub(super) viewers: Viewers,
    pub(super) channel: Uuid,
    pub(super) joined: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Access {
    project: Option<Uuid>,
    sequence: u64,
    direct: bool,
    listed: bool,
    revision: u64,
}

impl Sharing {
    fn access(&self, user: &str) -> Access {
        Access {
            project: self.local.project_id,
            sequence: self.local.project_sequence,
            direct: self.local.shared_with.contains(user),
            listed: self.reported.shared_with.iter().any(|id| id == user),
            revision: self.reported.authorization_revision,
        }
    }

    /// The server said something that this computer could not check and follow yet.
    fn has_open_ends(&self) -> bool {
        let (local, reported) = (&self.local, &self.reported);
        reported.close_request.is_some()
            || reported.project_id != local.project_id
            || reported.project_sequence > local.project_sequence
    }
}

impl Seat {
    pub(super) async fn join(
        &mut self,
        admission: &Admission,
        before: Access,
        viewer: Admitted,
    ) -> std::result::Result<(), Refuse> {
        let Admission {
            publication,
            credentials,
            ..
        } = admission;
        let sharing = publication.sharing.read().await;
        let current = sharing.access(&viewer.user);
        if !sharing.local.matches(&sharing.reported, credentials)
            || (viewer.user != credentials.user_id && !current.listed)
        {
            return Err(Refuse::access(text!(
                "This session is not shared with you."
            )));
        }
        if before != current
            || publication.pending_revocations.try_lock().is_err()
            || publication.cancel.is_cancelled()
        {
            return Err(Refuse::busy(text!(
                "The session's computer could not check this device. Try again."
            )));
        }
        let busy = || Refuse::busy(text!("Too many devices are connected to this session."));
        let mut viewers = self.viewers.lock().map_err(|_| busy())?;
        if viewers.len() >= VIEWERS || viewers.contains_key(&self.channel) {
            return Err(busy());
        }
        viewers.insert(self.channel, viewer);
        self.joined = true;
        Ok(())
    }

    pub(super) fn leave(&mut self) -> bool {
        std::mem::take(&mut self.joined)
            && self
                .viewers
                .lock()
                .is_ok_and(|mut viewers| viewers.remove(&self.channel).is_some())
    }
}

struct Shared {
    status: PublishedStatus,
    held: TerminalStatus,
    due: tokio::time::Instant,
}

impl Shared {
    fn waiting(&self) -> bool {
        *self.status.borrow() != self.held
    }

    fn send(&mut self, hosted: &Hosted) {
        self.held = self.status.borrow().clone();
        hosted.share(Some(self.held.clone()).filter(|status| *status != TerminalStatus::default()));
        self.due = tokio::time::Instant::now() + STATUS_SPACING;
    }
}

/// Lets others reach a shared session for as long as it runs.
pub(in super::super) async fn stay_reachable(
    network: &BackendClient,
    publication: &Arc<Publication>,
    mut output: PublicationOutput,
) {
    let mut backoff = Backoff::between(Duration::from_secs(1), Duration::from_secs(15));
    let enrolled = || network.credentials().is_ok_and(|current| current.enrolled);
    while !publication.requests.is_closed() {
        if !enrolled() {
            tokio::select! {
                () = publication.requests.closed() => {}
                () = publication.refresh.notified() => backoff.worked(),
            }
            continue;
        }
        drop(publication.pending_revocations.lock().await);
        let started = tokio::time::Instant::now();
        let result = run(network, publication, &mut output).await;
        if matches!(result, Err(Error::EnrollmentRequired)) || !enrolled() {
            backoff.worked();
            continue;
        }
        if let Err(error) = result {
            tracing::warn!(%error, "remote access interrupted; reconnecting");
        }
        if started.elapsed() >= STABLE_CONNECTION {
            backoff.worked();
        }
        tokio::select! {
            () = publication.requests.closed() => {}
            () = tokio::time::sleep(backoff.wait()) => {}
        }
    }
}

pub(super) async fn run(
    network: &BackendClient,
    publication: &Arc<Publication>,
    output: &mut PublicationOutput,
) -> Result<()> {
    let admission = Admission::now(network, publication)?;
    if !admission.credentials.enrolled {
        return Err(Error::EnrollmentRequired);
    }
    let current = admission.current().await?;
    admission.close_when_asked().await?;
    let mut hosted = network.inner.link.host(current.id, current.incarnation_id);
    drop(
        publication
            .requests
            .send(HostRequest::ResetPresence {
                owner: Some(admission.credentials.user_id),
            })
            .await,
    );
    let viewers = Viewers::default();
    let stop = publication.cancel.child_token();
    let _stop = stop.drop_guard_ref();
    let mut tasks = JoinSet::new();
    let mut trust = tokio::time::interval(TRUST_CHECK);
    trust.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    trust.tick().await;
    let mut shared = Shared {
        status: publication.status.clone(),
        held: TerminalStatus::default(),
        due: tokio::time::Instant::now(),
    };
    let look = async || Admission::now(network, publication)?.review(&viewers).await;
    let result = async {
        let mut up_to_date = true;
        loop {
            tokio::select! {
                biased;
                () = publication.refresh.notified() => up_to_date = look().await?,
                () = hosted.access_changed.notified() => up_to_date = look().await?,
                // The server tells every change, so without viewers there is seldom a reason to ask.
                _ = trust.tick() => {
                    let watched = viewers.lock().is_ok_and(|viewers| !viewers.is_empty());
                    if watched || !up_to_date || publication.sharing.read().await.has_open_ends() {
                        up_to_date = look().await?;
                    }
                }
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
                Ok(()) = shared.status.changed() => {}
                () = tokio::time::sleep_until(shared.due), if shared.waiting() => shared.send(&hosted),
                event = hosted.events.recv() => match event.ok_or(Error::Closed)? {
                    HostEvent::Refused(error) => return Err(error),
                    HostEvent::Viewer(visitor) => {
                        if tasks.len() < VIEWERS * 2 {
                            tasks.spawn(Admission::now(network, publication)?.serve(
                                visitor,
                                output.resubscribe(),
                                Arc::clone(&viewers),
                                stop.child_token(),
                            ));
                        }
                    }
                },
                frame = output.recv() => match frame {
                    Ok(PublishedFrame::Closed { .. }) | Err(broadcast::error::RecvError::Closed) => {
                        let _drained = tokio::time::timeout(Duration::from_secs(10), async {
                            while tasks.join_next().await.is_some() {}
                        })
                        .await;
                        publication.cancel.cancel();
                        return Ok(());
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                },
            }
        }
    }
    .await;
    stop.cancel();
    let _ended = tokio::time::timeout(Duration::from_secs(2), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    drop(
        publication
            .requests
            .send(HostRequest::ResetPresence { owner: None })
            .await,
    );
    result
}

impl Admission {
    pub(super) fn now(network: &BackendClient, publication: &Arc<Publication>) -> Result<Self> {
        Ok(Self {
            credentials: network.credentials()?,
            network: network.clone(),
            publication: Arc::clone(publication),
        })
    }

    /// The session as the server has it now. If the server lost it, it gets it again without its sharing.
    pub(super) async fn current(&self) -> Result<SessionDto> {
        let Self {
            network,
            publication,
            credentials,
        } = self;
        let _operation = network.inner.operations.read().await;
        credentials.check()?;
        let info = publication.sharing.read().await.local.clone();
        match network.read_session(credentials, info.session_id).await {
            Ok(dto) => {
                network
                    .observe_publication(publication, credentials, &dto)
                    .await?;
                Ok(publication.sharing.read().await.reported.clone())
            }
            Err(Error::Backend { status: 404, .. }) => {
                if publication.cancel.is_cancelled() {
                    return Err(Error::Stale);
                }
                publication.clear_sharing().await;
                let body = crate::network::backend_client::publication_body(
                    &info,
                    &credentials.keys.device_id,
                    None,
                );
                let dto: SessionDto = credentials
                    .device()
                    .ask(Method::POST, "api/sessions", body)
                    .await?;
                if !info.matches(&dto, credentials) {
                    return Err(Error::Stale);
                }
                publication.sharing.write().await.reported = dto.clone();
                tracing::info!(
                    "the server no longer had a session, so it has it again without its sharing"
                );
                Ok(dto)
            }
            Err(error) => Err(error),
        }
    }

    /// What a person may do with the session, if the owner chose them and the server lists them.
    pub(super) async fn access(&self, user: &str) -> Option<Access> {
        let sharing = self.publication.sharing.read().await;
        let checked = sharing.access(user);
        if user == self.credentials.user_id {
            return Some(checked);
        }
        if sharing.local.dosi || !checked.listed {
            return None;
        }
        let project = checked.project.is_some() && checked.project == sharing.reported.project_id;
        drop(sharing);
        (checked.direct || project && self.network.signed_friend(&self.credentials, user).await)
            .then_some(checked)
    }

    /// Checks the session and everybody who looks at it. Says whether this computer now follows
    /// what the server says.
    pub(super) async fn review(&self, viewers: &Viewers) -> Result<bool> {
        let Self {
            network,
            publication,
            credentials,
        } = self;
        let session = publication.sharing.read().await.local.session_id;
        let up_to_date = match network.read_session(credentials, session).await {
            Ok(dto) => {
                network
                    .observe_publication(publication, credentials, &dto)
                    .await?
            }
            Err(error) if error.unanswered() => {
                tracing::warn!(%error, "session access check got no answer; it will be tried again");
                false
            }
            Err(error) => return Err(error),
        };
        let connected = viewers
            .lock()
            .map_or_default(|viewers| viewers.values().cloned().collect::<Vec<_>>());
        let mut identities = BTreeMap::new();
        for viewer in connected {
            if self.access(&viewer.user).await.is_none() {
                viewer.cancel.cancel();
                continue;
            }
            if !identities.contains_key(&viewer.user) {
                let project = publication.sharing.read().await.local.project_id;
                let identity = network
                    .current_identity(credentials, project, &viewer.user)
                    .await;
                identities.insert(viewer.user.clone(), identity);
            }
            match &identities[&viewer.user] {
                Ok(identity) => {
                    if identity
                        .devices
                        .get(&viewer.device)
                        .is_none_or(|certificate| certificate.sig_public_key != viewer.key)
                    {
                        viewer.cancel.cancel();
                    }
                }
                Err(error) if error.unanswered() => {}
                Err(Error::Stale | Error::SignedOut | Error::Closed) => return Err(Error::Stale),
                Err(_) => viewer.cancel.cancel(),
            }
        }
        self.close_when_asked().await?;
        Ok(up_to_date)
    }

    pub(super) async fn close_when_asked(&self) -> Result<()> {
        let Self {
            network,
            publication,
            credentials,
        } = self;
        let (dto, earlier) = {
            let sharing = publication.sharing.read().await;
            (sharing.reported.clone(), sharing.local.restored_from)
        };
        let Some(request) = &dto.close_request else {
            return Ok(());
        };
        if publication.closing.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.access(&request.user_id).await.is_some() {
            let project = publication.sharing.read().await.local.project_id;
            match network
                .device_key(credentials, project, &request.user_id, &request.device_id)
                .await
            {
                Ok(key) => {
                    if key.is_some_and(|public| {
                        crate::network::backend_client::close_signature_holds(
                            &dto, earlier, &public,
                        )
                    }) {
                        return close(publication).await;
                    }
                }
                Err(error) if error.unanswered() => return Ok(()),
                Err(Error::Stale | Error::SignedOut | Error::Closed) => return Err(Error::Stale),
                Err(_) => {}
            }
        }
        tracing::warn!(session = %dto.id, "a request to close this session did not hold; it was removed");
        network.refuse_close(credentials, &dto).await
    }

    /// Shows the session to one visitor, for as long as they may see it.
    async fn serve(
        self,
        visitor: Visitor,
        output: PublicationOutput,
        viewers: Viewers,
        cancel: CancellationToken,
    ) {
        let channel = visitor.pipe.id();
        let mut seat = Seat {
            viewers,
            channel,
            joined: false,
        };
        let result = cancel
            .run_until_cancelled(self.connect(visitor, output, &mut seat, &cancel))
            .await
            .unwrap_or(Ok(()));
        if seat.leave() {
            cancel.cancel();
            let _outcome = tokio::time::timeout(
                Duration::from_millis(500),
                self.publication.requests.send(HostRequest::Disconnected {
                    connection_id: channel,
                }),
            )
            .await;
        }
        if let Err(error) = result
            && !matches!(error, Error::Closed | Error::Stale)
        {
            tracing::warn!(%error, "a view's connection to the session ended");
        }
    }

    async fn connect(
        &self,
        Visitor { pipe, user, device }: Visitor,
        output: PublicationOutput,
        seat: &mut Seat,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let Self {
            network,
            publication,
            credentials,
        } = self;
        let id = pipe.id();
        let peers = network.peers(credentials)?;
        let (route, paths) = Route::new(pipe, Role::Host);
        let mut channel = Channel::accept(route, &peers.keys).await?;
        let key = channel.peer_key()?;
        let before = match self.admit(&user, &device, &key).await {
            Ok(access) => access,
            Err(refuse) => {
                channel.send(&Frame::Refuse(refuse)).await?;
                channel.close().await;
                return Ok(());
            }
        };
        let info = publication.sharing.read().await.local.clone();
        let accept = Frame::Accept(Accept {
            protocol_version: crate::limits::CHANNEL_VERSION,
            session_id: info.session_id,
            incarnation_id: info.incarnation_id,
            host_device_id: credentials.keys.device_id.clone(),
            canvas_only: info.dosi,
        });
        if channel.version().is_err() {
            channel.send(&accept).await?;
            channel.close().await;
            return Ok(());
        }
        let admitted = Admitted {
            user: user.clone(),
            device: device.clone(),
            key: key.clone(),
            cancel: cancel.clone(),
        };
        if let Err(refuse) = seat.join(self, before, admitted).await {
            channel.send(&Frame::Refuse(refuse)).await?;
            channel.close().await;
            return Ok(());
        }
        channel.send(&accept).await?;
        publication
            .requests
            .send(HostRequest::Connected {
                connection_id: id,
                user_id: user.clone(),
                device_id: device.clone(),
                lifetime: cancel.child_token(),
            })
            .await
            .map_err(|_| Error::Closed)?;
        let authorization = cancel.child_token();
        let _authorization = authorization.clone().drop_guard();
        let link = paths.link();
        let viewer = OtherEnd {
            key,
            pipe: id,
            own: user == credentials.user_id,
        };
        let finder = Finder::host(peers, paths, viewer);
        let (ended, channel) = {
            let mut stream = Stream::new(
                channel,
                output,
                &publication.requests,
                Controller {
                    connection: id,
                    authorization,
                },
                finder,
                link,
                Typed::new(Arc::clone(&publication.lines), device),
                !info.dosi,
            );
            (stream.serve().await, stream.channel)
        };
        if ended.is_ok() {
            channel.close().await;
        }
        ended
    }

    pub(super) async fn admit(
        &self,
        user: &str,
        device: &str,
        key: &[u8],
    ) -> std::result::Result<Access, Refuse> {
        let Self {
            network,
            publication,
            credentials,
        } = self;
        let checked = self
            .access(user)
            .await
            .ok_or_else(|| Refuse::access(text!("This session is not shared with you.")))?;
        let project = publication.sharing.read().await.local.project_id;
        match network.device_key(credentials, project, user, device).await {
            Ok(Some(approved)) if approved == key => Ok(checked),
            Ok(_) => Err(Refuse::access(text!("This device is not approved."))),
            Err(Error::Trust(_)) => Err(Refuse::access(text!(
                "The owner of this session must trust your identity in Friends first."
            ))),
            Err(_) => Err(Refuse::busy(text!(
                "The session's computer could not check this device. Try again."
            ))),
        }
    }
}

async fn close(publication: &Publication) -> Result<()> {
    let closed = ask(&publication.requests, |reply| HostRequest::Control {
        connection_id: Uuid::nil(),
        control: TerminalControl::Close,
        authorization: CancellationToken::new(),
        reply,
    })
    .await?;
    publication.closing.store(true, Ordering::Release);
    tokio::spawn(tokio::time::timeout(CONTROL_TIMEOUT, closed));
    Ok(())
}
