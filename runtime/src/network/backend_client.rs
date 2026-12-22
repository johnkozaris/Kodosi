use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::{
    Mutex, RwLock as AsyncRwLock, RwLockReadGuard, RwLockWriteGuard, broadcast, mpsc, oneshot,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    BackendConfig, BackendEvent, BackendReply, Error, Identity, NetworkEvent, RemoteConnection,
    Result, crypto,
    http::{Credentials, Http},
    invalid, terminal_connections, untrusted,
    wire::{self, SessionDto},
};
use crate::identity::{
    self,
    device_cert::{build_cert_for, build_self_cert},
    friends::FriendLists,
    keys::DeviceKeys,
    loopback::{self, Loopback},
    oidc::{APP_REDIRECT, BrowserLogin, DiscoveryCache, Oidc, Tokens},
    pins::{IdentityBundle, Pins, VerifiedIdentity},
    qr_code,
    signed_device_list::{DeviceListEntry, build_bootstrap_list, build_replacement_list},
    storage::Secrets,
};

#[derive(Clone)]
pub(crate) struct BackendClient {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) http: Http,
    pub(crate) config: BackendConfig,
    pub(crate) generation: AtomicU64,
    pub(crate) credentials: RwLock<Option<Credentials>>,
    pub(crate) state: Mutex<State>,
    pub(crate) operations: AsyncRwLock<()>,
    token_refresh: Mutex<()>,
    friends_sync: Mutex<()>,
    oidc_discovery: DiscoveryCache,
    pub(crate) events: broadcast::Sender<BackendEvent>,
    pub(crate) shutdown: CancellationToken,
    initialized: AtomicBool,
    #[cfg(feature = "host")]
    pub(crate) publications: Mutex<BTreeMap<Uuid, Arc<terminal_connections::Publication>>>,
    pub(crate) connections: Mutex<Vec<CancellationToken>>,
    pub(crate) link: Arc<terminal_connections::Link>,
    pub(crate) calls: terminal_connections::Lines,
    channel_keys: std::sync::Mutex<Option<Arc<terminal_connections::ChannelKeys>>>,
    peers: std::sync::Mutex<Option<Arc<terminal_connections::Peers>>>,
    identities: std::sync::Mutex<BTreeMap<String, device_identity::KeptIdentity>>,
    sessions: std::sync::Mutex<BTreeMap<Uuid, SessionDto>>,
    notifications: Mutex<Option<CancellationToken>>,
    restore_pending: AtomicBool,
    enrollment_checked: AtomicU64,
    renew_connections: AtomicBool,
    identity_settled: AtomicBool,
    update_required: AtomicBool,
    restoring: std::sync::Mutex<Option<crate::protocol::AuthRestoringReason>>,
    deleted: std::sync::Mutex<Option<String>>,
    secrets: Secrets,
    pub(crate) pins: Arc<std::sync::Mutex<Pins>>,
    pub(crate) friends_changed: tokio::sync::Notify,
    retry: tokio::sync::Notify,
    signing_in: std::sync::Mutex<SigningIn>,
    sign_ins: std::sync::Mutex<Option<mpsc::Sender<SignIn>>>,
    projects: Mutex<projects::ProjectCache>,
    #[cfg(feature = "host")]
    owner: tokio::sync::watch::Sender<Option<String>>,
}

pub(crate) struct SignIn {
    pub(crate) user_id: String,
    pub(crate) handle: String,
    pub(crate) request_id: String,
    pub(crate) reply: oneshot::Sender<Result<()>>,
}

/// The sign-in that runs. A new one, a cancel and a sign-out end it together with its page.
#[derive(Default)]
struct SigningIn {
    cancel: CancellationToken,
    page: Option<AppLogin>,
}

/// A sign-in page that the app shows itself.
struct AppLogin {
    login: BrowserLogin,
    generation: u64,
    until: tokio::time::Instant,
    request: String,
}

enum OperationGuard<'a> {
    Shared(#[expect(dead_code, reason = "held for lock lifetime")] RwLockReadGuard<'a, ()>),
    Exclusive(#[expect(dead_code, reason = "held for lock lifetime")] RwLockWriteGuard<'a, ()>),
}

pub(crate) const SIGN_IN_LIFE: Duration = Duration::from_mins(15);
const PAUSE_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct State {
    tokens: Option<Tokens>,
    unsaved_tokens: bool,
    token_save_failing: bool,
    blocked_devices: BTreeSet<(String, String)>,
    account_cancel: CancellationToken,
    link: Option<enrollment::PendingLink>,
    offer: Option<enrollment::PendingOffer>,
    deletion: Option<tokio::time::Instant>,
    friend_lists: FriendLists,
    changed_friends: BTreeSet<String>,
    #[cfg(feature = "host")]
    friend_misses: BTreeMap<String, tokio::time::Instant>,
}

impl BackendClient {
    pub(crate) fn new(config: BackendConfig) -> Result<Self> {
        let http = Http::new(config.api_url.clone())?;
        let pins = Pins::load(config.data_root.join("network/device-pins.json"))?;
        let friend_lists = FriendLists::load(config.data_root.join("network/friend-lists.json"))?;
        let blocked_devices =
            match std::fs::read(config.data_root.join(device_identity::BLOCKED_DEVICES)) {
                Ok(bytes) => {
                    if bytes.len() > 1024 * 1024 {
                        return Err(invalid(
                            "Pending device removals exceed their storage limit.",
                        ));
                    }
                    serde_json::from_slice(&bytes)?
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
                Err(error) => return Err(error.into()),
            };
        let secrets = Secrets::new(
            config.data_root.join("secrets"),
            &config.secret_service,
            config.isolated,
        );
        let (events, _) = broadcast::channel(128);
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                config,
                generation: AtomicU64::new(1),
                credentials: RwLock::new(None),
                state: Mutex::new(State {
                    tokens: None,
                    unsaved_tokens: false,
                    token_save_failing: false,
                    blocked_devices,
                    account_cancel: CancellationToken::new(),
                    link: None,
                    offer: None,
                    friend_lists,
                    changed_friends: BTreeSet::new(),
                    #[cfg(feature = "host")]
                    friend_misses: BTreeMap::new(),
                    deletion: None,
                }),
                operations: AsyncRwLock::new(()),
                token_refresh: Mutex::new(()),
                friends_sync: Mutex::new(()),
                oidc_discovery: Arc::default(),
                events,
                shutdown: CancellationToken::new(),
                initialized: AtomicBool::new(false),
                #[cfg(feature = "host")]
                publications: Mutex::new(BTreeMap::new()),
                connections: Mutex::new(Vec::new()),
                link: Arc::default(),
                calls: terminal_connections::Lines::default(),
                channel_keys: std::sync::Mutex::new(None),
                peers: std::sync::Mutex::new(None),
                identities: std::sync::Mutex::default(),
                sessions: std::sync::Mutex::default(),
                notifications: Mutex::new(None),
                restore_pending: AtomicBool::new(true),
                enrollment_checked: AtomicU64::new(0),
                renew_connections: AtomicBool::new(false),
                identity_settled: AtomicBool::new(false),
                update_required: AtomicBool::new(false),
                restoring: std::sync::Mutex::new(None),
                deleted: std::sync::Mutex::new(None),
                secrets,
                pins: Arc::new(std::sync::Mutex::new(pins)),
                friends_changed: tokio::sync::Notify::new(),
                retry: tokio::sync::Notify::new(),
                signing_in: std::sync::Mutex::default(),
                sign_ins: std::sync::Mutex::new(None),
                projects: Mutex::new(projects::ProjectCache::default()),
                #[cfg(feature = "host")]
                owner: tokio::sync::watch::channel(None).0,
            }),
        })
    }

    pub(crate) fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    pub(crate) fn retry_now(&self) {
        self.inner.retry.notify_one();
        self.inner.link.retry_now();
    }

    pub(crate) fn pause(&self) -> impl Future<Output = ()> + Send + use<> {
        self.inner.link.set_background(true);
        let link = Arc::clone(&self.inner.link);
        let peers = self.kept_peers();
        async move {
            if let Some(peers) = peers {
                peers.forget_bound().await;
            }
            drop(tokio::time::timeout(PAUSE_WAIT, link.until_down()).await);
        }
    }

    pub(crate) fn resume(&self) {
        self.inner.link.set_background(false);
    }

    pub(crate) fn network_changed(&self) {
        self.retry_now();
        self.inner.link.probe();
        if let Some(peers) = self.kept_peers() {
            peers.network_changed();
        }
    }

    fn kept_peers(&self) -> Option<Arc<terminal_connections::Peers>> {
        self.inner.peers.lock().ok()?.clone()
    }

    pub(crate) fn ready_event(&self, user_id: &str, enrolled: bool) -> Value {
        let display_name = self.inner.credentials.read().ok().and_then(|credentials| {
            credentials
                .as_ref()
                .filter(|credentials| credentials.user_id == user_id)
                .map(|credentials| credentials.display_name.clone())
        });
        let mut event = json!({"type":"auth.ready","userId":user_id,"displayName":display_name,"enrolled":enrolled});
        self.credential_fields(&mut event);
        event
    }

    fn credential_fields(&self, event: &mut Value) {
        if let Some((store, folder)) = self.inner.secrets.location() {
            event["credentialStore"] = json!(store);
            if let Some(folder) = folder {
                event["credentialFolder"] = json!(folder.display().to_string());
            }
        }
    }

    pub(crate) fn deleted_account(&self) -> Option<String> {
        self.inner.deleted.lock().ok()?.clone()
    }

    pub(crate) fn needs_update(&self) -> bool {
        self.inner.update_required.load(Ordering::Acquire)
    }

    #[cfg(feature = "host")]
    pub(crate) fn owner(&self) -> tokio::sync::watch::Receiver<Option<String>> {
        self.inner.owner.subscribe()
    }

    pub(crate) fn identity(&self) -> Option<Identity> {
        if !self.inner.identity_settled.load(Ordering::Acquire) {
            return None;
        }
        let credentials = self.inner.credentials.read().ok()?;
        credentials.as_ref().map(|credentials| Identity {
            user_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            display_name: credentials.display_name.clone(),
            enrolled: credentials.enrolled,
        })
    }
    pub(crate) fn events(&self) -> broadcast::Receiver<BackendEvent> {
        self.inner.events.subscribe()
    }

    pub(crate) async fn initialize(&self) -> Result<()> {
        let generation = self.generation();
        if self.inner.initialized.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let this = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            let mut failure = crate::diagnostics::Repeats::new();
            loop {
                tokio::select! {
                    ()=this.inner.shutdown.cancelled()=>break,
                    _=tick.tick()=>{}
                    ()=this.inner.retry.notified()=>{}
                }
                if this.inner.link.in_background() {
                    tokio::select! {
                        ()=this.inner.shutdown.cancelled()=>break,
                        ()=this.inner.link.until_background(false)=>{}
                    }
                }
                let Ok(_operation) = this.inner.operations.try_write() else {
                    continue;
                };
                let result = if this.identity().is_some() {
                    this.refresh().await
                } else if this.inner.restore_pending.load(Ordering::Acquire) {
                    this.restore_saved(this.generation()).await
                } else {
                    Ok(())
                };
                match this.sign_in_kept(result).await {
                    Ok(()) => failure.worked(),
                    Err(error) if error.user_facing() && failure.new_failure(&error) => {
                        tracing::warn!(%error, "the account was not refreshed; it will be tried again");
                    }
                    Err(_) => {}
                }
            }
        });
        let _operation = self.inner.operations.write().await;
        terminal_connections::check_generation(self, generation)?;
        let restored = self.restore_saved(generation).await;
        match self.sign_in_kept(restored).await {
            Err(error) if error.unanswered() => {
                tracing::warn!(%error, "saved sign-in was not restored; it will be tried again");
                Ok(())
            }
            result => result,
        }
    }

    pub(crate) async fn execute(&self, operation: &str, args: Value) -> Result<BackendReply> {
        match self.dispatch(operation, args).await {
            Err(Error::AccountDeleted) => {
                let _operation = self.inner.operations.write().await;
                self.sign_in_kept(Err(Error::AccountDeleted)).await?;
                Err(Error::Stale)
            }
            Err(Error::UpdateRequired) => {
                self.update_required();
                Err(Error::UpdateRequired)
            }
            Err(Error::Stale) if operation == "auth.login.start" => {
                Err(Error::Text(sign_in_cancelled()))
            }
            result => result,
        }
    }

    pub(crate) fn update_required(&self) {
        if !self.inner.update_required.swap(true, Ordering::AcqRel) {
            self.emit_for(
                self.generation(),
                self.identity().map(|identity| identity.user_id),
                json!({"type":"system.updateRequired"}),
            );
        }
    }

    async fn operation_guard(&self, operation: &str) -> OperationGuard<'_> {
        if runs_beside_others(operation) {
            OperationGuard::Shared(self.inner.operations.read().await)
        } else {
            OperationGuard::Exclusive(self.inner.operations.write().await)
        }
    }

    async fn dispatch(&self, operation: &str, args: Value) -> Result<BackendReply> {
        let starting = if matches!(
            operation,
            "auth.logout" | "auth.login.start" | "auth.login.cancel"
        ) {
            if operation != "auth.login.start"
                && let Some(credentials) = self
                    .inner
                    .credentials
                    .read()
                    .map_err(|_| Error::Closed)?
                    .as_ref()
            {
                credentials.cancel.cancel();
            }
            let mut signing_in = self.inner.signing_in.lock().map_err(|_| Error::Closed)?;
            signing_in.cancel.cancel();
            signing_in.page = None;
            (operation == "auth.login.start").then(|| {
                signing_in.cancel = self.inner.shutdown.child_token();
                signing_in.cancel.clone()
            })
        } else {
            None
        };
        let before = self.generation();
        let _operation = self.operation_guard(operation).await;
        terminal_connections::check_generation(self, before)?;
        let request = wire::text(&args, "requestId")?.to_owned();
        let mut events = Vec::new();
        let mut answered_later = false;
        match operation {
            "auth.login.start" => {
                if let Some(event) = self
                    .start_login(before, &args, request, starting.ok_or(Error::Stale)?)
                    .await?
                {
                    events.push(event.into());
                    answered_later = true;
                }
            }
            "auth.login.finish" => {
                let answer = reqwest::Url::parse(wire::text(&args, "url")?)
                    .map_err(|_| invalid("The sign-in answer is not an address."))?;
                let (page, cancel) = {
                    let mut signing_in = self.inner.signing_in.lock().map_err(|_| Error::Closed)?;
                    let page = signing_in.page.take_if(|page| page.login.owns(&answer));
                    let page =
                        page.ok_or_else(|| invalid("This answer does not belong to the sign-in."))?;
                    (page, signing_in.cancel.clone())
                };
                if tokio::time::Instant::now() > page.until {
                    return Err(Error::Text(text!("The sign-in took too long. Try again.")));
                }
                let oidc = self.oidc()?;
                let this = self.clone();
                tokio::spawn(async move {
                    let tokens = oidc.redeem(&page.login, &answer);
                    this.complete_login(tokens, cancel, page.generation, page.request)
                        .await;
                });
            }
            "auth.logout" => {
                self.unregister_push_before_sign_out().await;
                self.logout().await?;
                events.push(json!({"type":"auth.required","reason":"signedOut"}).into());
            }
            "auth.login.cancel" => {
                self.logout().await?;
                events.push(json!({"type":"auth.required","reason":"cancelled"}).into());
            }
            "auth.deleteAccount" => {
                let credentials = self.credentials()?;
                let profile: Value = self
                    .inner
                    .http
                    .bearer(Method::GET, "api/me", &credentials.token, None)
                    .await?;
                if let Some(page) = profile.get("deletionUri").and_then(Value::as_str) {
                    let page = self.deletion_page(page)?;
                    events.push(json!({"type":"auth.deletion_pending","requestId":request,"confirmationUri":page}).into());
                    answered_later = true;
                    self.watch_deletion(credentials, request).await;
                } else {
                    let _response: Value = self
                        .inner
                        .http
                        .bearer(Method::DELETE, "api/me", &credentials.token, None)
                        .await?;
                    credentials.cancel.cancel();
                    self.forget_deleted_account().await?;
                    events.push(json!({"type":"auth.required","reason":"accountDeleted"}).into());
                }
            }
            "auth.deleteAccount.cancel" => {
                self.inner.state.lock().await.deletion = None;
            }
            "auth.refresh" => {
                let refreshed = self.refresh().await;
                self.sign_in_kept(refreshed).await?;
                if let Some(identity) = self.identity() {
                    events.push(
                        self.ready_event(&identity.user_id, identity.enrolled)
                            .into(),
                    );
                }
            }
            "devices.refresh" => {
                events.extend(self.device_events().await?);
            }
            "devices.reset" => {
                events.extend(self.reset_devices().await?);
            }
            "devices.reset.cancel" => {
                self.cancel_reset(wire::text(&args, "resetId")?).await?;
                events.extend(self.device_events_after_change().await);
            }
            "devices.link.startSelf" => {
                let scanned = args.get("code").and_then(Value::as_str);
                let mut result =
                    json!({"type":"devices.result","requestId":request,"operation":operation});
                let shown = self.start_link(scanned).await?;
                if let Some(shown) = &shown {
                    result["qr"] = json!(qr_code::rows(&shown.link));
                    result["code"] = json!(shown.code);
                }
                events.push(result.into());
                self.watch_link(shown.is_none()).await;
            }
            "devices.link.offer" => {
                let link = self.offer_link().await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"qr":qr_code::rows(&link),"text":link}).into());
            }
            "devices.link.offer.cancel" => {
                self.cancel_offer().await;
                events.push(
                    json!({"type":"devices.link.offerResolved","outcome":"cancelled"}).into(),
                );
            }
            "devices.link.cancelSelf" => {
                self.cancel_link().await?;
                events
                    .push(json!({"type":"devices.link.selfResolved","outcome":"cancelled"}).into());
            }
            "devices.link.check" => {
                let label = self.link_label(wire::text(&args, "code")?).await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"deviceLabel":label}).into());
            }
            "devices.link.approve" => {
                let label = self.approve_link(wire::text(&args, "code")?).await?;
                events.push(
                    json!({"type":"devices.link.resolved","deviceLabel":label,"outcome":"approved"}).into(),
                );
                events.extend(self.device_events_after_change().await);
            }
            "devices.revoke" => {
                self.revoke_device(wire::text(&args, "deviceId")?).await?;
                events.extend(self.device_events_after_change().await);
            }
            "devices.recovery.create" => {
                let key = self.create_recovery_key().await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"key":key}).into());
                events.extend(self.device_events_after_change().await);
            }
            "devices.recovery.use" => {
                events.extend(self.use_recovery_key(wire::text(&args, "key")?).await?);
            }
            "push.register" => self.register_push(&args).await?,
            "push.unregister" => self.unregister_push().await?,
            "project.act" => events.extend(self.act_in_project(&args).await?),
            "friends.refresh" => events.push(self.friend_event().await?.into()),
            operation if operation.starts_with("friends.") => {
                events.extend(self.friend_command(operation, &args).await?);
            }
            "session.list" => events.push(self.session_event().await?),
            #[cfg(feature = "host")]
            "session.share" => {
                let id = wire::id(&args, "sessionId")?;
                let expected = wire::id(&args, "expectedRuntimeIncarnationId")?;
                let users = serde_json::from_value(args["userIds"].clone())?;
                let reviewed = serde_json::from_value(args["expectedUserIds"].clone())?;
                self.set_shares(id, expected, reviewed, users).await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args).into());
            }
            "session.leave" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let _response:Value=self.inner.http.device(Method::DELETE,&format!("api/sessions/{}/members/me",current.id),&credentials,Some(json!({"incarnationId":current.incarnation_id,"expectedRevision":current.authorization_revision}))).await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args).into());
            }
            "session.unread" => {
                let id = wire::id(&args, "sessionId")?;
                self.mark(Marked::Session(id), args["unread"] == true)
                    .await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args).into());
            }
            "session.hide" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let _response: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/sessions/{}/hidden", current.id),
                        &credentials,
                        Some(json!({"incarnationId":current.incarnation_id})),
                    )
                    .await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args).into());
            }
            "session.close" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let request = Self::close_request(&credentials, &current)?;
                let _response: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/sessions/{}/close-request", current.id),
                        &credentials,
                        Some(request),
                    )
                    .await?;
                events.push(self.session_event().await?);
                let mut result = session_result(operation, &args);
                if !current.host_online {
                    result["text"] = json!(format!(
                        "{} is offline. The session closes when it is back.",
                        current.host_name
                    ));
                }
                events.push(result.into());
            }
            "session.rename" | "session.attachProject" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let id = current.id;
                if operation == "session.rename" {
                    let _response:Value=self.inner.http.device(Method::PATCH,&format!("api/sessions/{id}"),&credentials,Some(json!({"incarnationId":current.incarnation_id,"expectedRevision":current.authorization_revision,"name":wire::text(&args,"name")?}))).await?;
                } else {
                    let previous: Option<Uuid> =
                        serde_json::from_value(args["expectedProjectId"].clone())?;
                    let people: Vec<String> =
                        serde_json::from_value(args["expectedUserIds"].clone())?;
                    #[cfg(feature = "host")]
                    let kept = self.kept_sharing(&credentials, &current).await?;
                    #[cfg(feature = "phone")]
                    let kept = None;
                    let (place, members) =
                        kept.unwrap_or_else(|| (current.project_id, current.shared_with.clone()));
                    if place != previous || !crate::protocol::same_participants(&members, &people) {
                        return Err(Error::Text(crate::runtime::sharing_changed()));
                    }
                    let project: Option<Uuid> = serde_json::from_value(args["projectId"].clone())?;
                    let history = if let Some(project) = project {
                        self.refresh_project_keys(
                            &credentials,
                            project,
                            false,
                            &mut projects::Lookups::default(),
                        )
                        .await?;
                        self.project_history(&credentials, project).await?
                    } else {
                        String::new()
                    };
                    let choice = Self::project_choice(&credentials, &current, project, &history)?;
                    self.inner.http.device::<SessionDto>(
                        Method::PUT,
                        &format!("api/sessions/{id}/project"),
                        &credentials,
                        Some(json!({
                            "incarnationId":current.incarnation_id, "expectedRevision":current.authorization_revision,
                            "projectId":project, "choice":choice
                        })),
                    ).await?;
                }
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args).into());
            }
            "project.list" => events.push(self.project_list().await?.into()),
            "project.open" => {
                let credentials = self.credentials()?;
                let id = wire::id(&args, "projectId")?;
                let value: Value = self
                    .inner
                    .http
                    .device(
                        Method::GET,
                        &format!("api/projects/{id}"),
                        &credentials,
                        None,
                    )
                    .await?;
                events.push(json!({"type":"project.result","requestId":args["requestId"],"operation":operation,
                    "projectId":id,"project":value["project"],"members":members_with_friend_only(&value)}).into());
            }
            "project.create"
            | "project.rename"
            | "project.delete"
            | "project.unread"
            | "project.invite"
            | "project.invitation.accept"
            | "project.invitation.reject"
            | "project.removeMember"
            | "project.leave" => {
                self.project_mutation(operation, &args).await?;
                events.push(self.project_list().await?.into());
                events.push(json!({"type":"project.result","requestId":args["requestId"],"projectId":args.get("projectId"),"operation":operation}).into());
            }
            _ => return Err(invalid("Unsupported network command.")),
        }
        if !matches!(
            operation,
            "auth.logout" | "auth.login.start" | "auth.login.cancel" | "auth.deleteAccount"
        ) && before != self.generation()
        {
            return Err(Error::Stale);
        }
        Ok(BackendReply {
            generation: self.generation(),
            user_id: self.identity().map(|value| value.user_id),
            events,
            answered_later,
        })
    }

    fn emit_as(&self, credentials: &Credentials, event: impl Into<NetworkEvent>) {
        self.emit_for(
            credentials.generation,
            Some(credentials.user_id.clone()),
            event,
        );
    }

    pub(crate) fn emit_for(
        &self,
        generation: u64,
        user_id: Option<String>,
        event: impl Into<NetworkEvent>,
    ) {
        let _outcome = self.inner.events.send(BackendEvent {
            generation,
            user_id,
            event: event.into(),
        });
    }

    pub(crate) fn check_credentials(&self, credentials: &Credentials) -> Result<()> {
        if credentials.generation != self.generation()
            || credentials.cancel.is_cancelled()
            || self.inner.shutdown.is_cancelled()
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    fn update_credentials<T>(
        &self,
        expected: &Credentials,
        apply: impl FnOnce(&mut Credentials) -> T,
    ) -> Result<T> {
        let mut slot = self.inner.credentials.write().map_err(|_| Error::Closed)?;
        self.check_credentials(expected)?;
        let current = slot
            .as_mut()
            .filter(|entry| {
                entry.generation == expected.generation && entry.user_id == expected.user_id
            })
            .ok_or(Error::Stale)?;
        Ok(apply(current))
    }

    pub(crate) fn credentials(&self) -> Result<Credentials> {
        let credentials = self
            .inner
            .credentials
            .read()
            .map_err(|_| Error::Closed)?
            .clone()
            .ok_or(Error::SignedOut)?;
        self.check_credentials(&credentials)?;
        Ok(credentials)
    }

    /// Signs this person in without a server.
    #[cfg(test)]
    pub(crate) fn sign_in_as(&self, user: &str, keys: impl Into<Arc<DeviceKeys>>) -> Credentials {
        let credentials = Credentials {
            user_id: user.to_owned(),
            display_name: "You".to_owned(),
            token: Zeroizing::new("token".to_owned()),
            keys: keys.into(),
            enrolled: true,
            notice: None,
            generation: self.generation(),
            cancel: self
                .inner
                .state
                .try_lock()
                .expect("state")
                .account_cancel
                .clone(),
        };
        *self.inner.credentials.write().expect("credentials") = Some(credentials.clone());
        credentials
    }

    #[cfg(test)]
    pub(crate) fn assume_identity(&self, identity: Identity) {
        let mut keys = DeviceKeys::generate().expect("device keys");
        keys.device_id = identity.device_id;
        let mut credentials = self.sign_in_as(&identity.user_id, keys);
        credentials.display_name = identity.display_name;
        credentials.enrolled = identity.enrolled;
        *self.inner.credentials.write().expect("credentials") = Some(credentials);
        self.inner.identity_settled.store(true, Ordering::Release);
    }

    pub(crate) fn channel_keys(
        &self,
        credentials: &Credentials,
    ) -> Result<Arc<terminal_connections::ChannelKeys>> {
        let kept = self
            .inner
            .channel_keys
            .lock()
            .map_err(|_| Error::Closed)?
            .as_ref()
            .filter(|keys| keys.belongs_to(credentials.keys.signing_public()))
            .map(Arc::clone);
        if let Some(keys) = kept {
            return Ok(keys);
        }
        let keys = Arc::new(terminal_connections::ChannelKeys::new(
            credentials.keys.signing_pkcs8(),
            credentials.keys.signing_public(),
        )?);
        *self.inner.channel_keys.lock().map_err(|_| Error::Closed)? = Some(Arc::clone(&keys));
        Ok(keys)
    }

    pub(crate) fn peers(
        &self,
        credentials: &Credentials,
    ) -> Result<Arc<terminal_connections::Peers>> {
        let keys = self.channel_keys(credentials)?;
        let mut peers = self.inner.peers.lock().map_err(|_| Error::Closed)?;
        if let Some(kept) = peers.as_ref().filter(|kept| kept.uses(&keys)) {
            return Ok(Arc::clone(kept));
        }
        let fresh = terminal_connections::Peers::new(keys);
        *peers = Some(Arc::clone(&fresh));
        drop(peers);
        Ok(fresh)
    }

    pub(crate) async fn connect_remote(&self, id: Uuid) -> Result<RemoteConnection> {
        let generation = self.generation();
        terminal_connections::check_generation(self, generation)?;
        self.renew_token().await?;
        let credentials = self.credentials()?;
        if credentials.generation != generation {
            return Err(Error::Stale);
        }
        terminal_connections::connect_remote(self.clone(), credentials, id).await
    }

    pub(crate) async fn ask_computer(&self, device: &str, request: Value) -> Result<Value> {
        terminal_connections::ask_computer(self, device, request).await
    }

    pub(crate) async fn public_ipv4(&self) -> Option<std::net::Ipv4Addr> {
        let credentials = self.credentials().ok()?;
        self.peers(&credentials).ok()?.public_ipv4().await
    }

    #[cfg(feature = "host")]
    pub(crate) fn answer_calls(&self, answering: terminal_connections::Answering) {
        terminal_connections::answer_calls(self.clone(), answering);
    }
}

fn runs_beside_others(operation: &str) -> bool {
    matches!(
        operation,
        "friends.refresh"
            | "push.register"
            | "push.unregister"
            | "project.list"
            | "project.open"
            | "project.act"
            | "project.create"
            | "project.rename"
            | "project.delete"
            | "project.unread"
            | "project.invite"
            | "project.invitation.accept"
            | "project.invitation.reject"
            | "project.removeMember"
            | "project.leave"
            | "session.list"
            | "session.share"
            | "session.leave"
            | "session.unread"
            | "session.hide"
            | "session.close"
            | "session.rename"
            | "session.attachProject"
    )
}

fn path_segment(value: &str) -> Result<String> {
    if value.is_empty() || value.len() > 256 {
        return Err(invalid("Invalid resource identity."));
    }
    let mut url =
        reqwest::Url::parse("https://path.invalid/").map_err(|_| invalid("Invalid URL."))?;
    url.path_segments_mut()
        .map_err(|()| invalid("Invalid URL."))?
        .push(value);
    Ok(url.path().trim_start_matches('/').to_owned())
}

pub(crate) fn host_label() -> String {
    let label = device_label().or_else(|| {
        std::env::var("HOSTNAME")
            .ok()
            .and_then(|value| normalize_host_label(&value))
    });
    #[cfg(feature = "host")]
    let label = label.or_else(|| {
        kodosi_os::process::computer_name().and_then(|value| normalize_host_label(&value))
    });
    label.unwrap_or_else(|| "Unnamed computer".to_owned())
}

pub(crate) fn device_label() -> Option<String> {
    std::env::var("KODOSI_DEVICE_LABEL")
        .ok()
        .and_then(|value| normalize_host_label(&value))
}

fn normalize_host_label(value: &str) -> Option<String> {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory as _};
    let visible = value
        .chars()
        .filter(|letter| {
            matches!(letter, '\u{200C}' | '\u{200D}')
                || letter.general_category() != GeneralCategory::Format
        })
        .collect::<String>();
    let value = visible.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    Some(
        value[..value.floor_char_boundary(128)]
            .trim_end()
            .to_owned(),
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Marked {
    Session(Uuid),
    Project(Uuid),
}

mod account;
pub(crate) use account::DELETION_LIFE;
mod device_identity;
mod enrollment;
mod friends;
pub(crate) use friends::shareable;
mod notifications;
mod projects;
#[cfg(test)]
pub(crate) use projects::NotesServer;
use projects::members_with_friend_only;
pub(crate) use projects::{NoteWrite, NotesPage, ProjectMember};
#[cfg(feature = "host")]
mod publications;
#[cfg(feature = "host")]
pub(crate) use publications::publication_body;
mod push;
mod recovery;
mod session_close;
#[cfg(feature = "host")]
pub(crate) use session_close::close_signature_holds;
mod session_projects;
mod sessions;
use sessions::session_result;
mod sign_in;
use sign_in::sign_in_cancelled;
#[cfg(test)]
mod tests;
