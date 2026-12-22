use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::{Mutex, RwLock as AsyncRwLock, RwLockReadGuard, broadcast, mpsc, oneshot};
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
use crate::Command;
use crate::identity::{
    self,
    device_cert::{build_cert_for, build_self_cert},
    friends::FriendLists,
    keys::DeviceKeys,
    loopback::{self, Loopback},
    oidc::{APP_REDIRECT, BrowserLogin, Oidc, Tokens},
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
    pub(crate) http: Arc<Http>,
    pub(crate) config: BackendConfig,
    signed_in: RwLock<account::SignedIn>,
    /// Commands that change the sign-in, the devices or the friends hold it alone.
    pub(crate) operations: AsyncRwLock<()>,
    kept: Mutex<Kept>,
    friends_sync: Mutex<()>,
    oidc: Oidc,
    pub(crate) events: broadcast::Sender<BackendEvent>,
    pub(crate) shutdown: CancellationToken,
    initialized: AtomicBool,
    pub(crate) link: Arc<terminal_connections::Link>,
    pub(crate) calls: terminal_connections::Lines,
    channel_keys: std::sync::Mutex<Option<Arc<terminal_connections::ChannelKeys>>>,
    peers: std::sync::Mutex<Option<Arc<terminal_connections::Peers>>>,
    update_required: AtomicBool,
    deleted: std::sync::Mutex<Option<String>>,
    secrets: Secrets,
    pub(crate) pins: Arc<std::sync::Mutex<Pins>>,
    pub(crate) friends_changed: tokio::sync::Notify,
    retry: tokio::sync::Notify,
    signing_in: std::sync::Mutex<sign_in::SigningIn>,
    sign_ins: std::sync::Mutex<Option<mpsc::Sender<SignIn>>>,
    #[cfg(feature = "host")]
    owner: tokio::sync::watch::Sender<Option<String>>,
}

/// What this device saves for each account that signs in on it, beside the pins.
struct Kept {
    friend_lists: FriendLists,
    blocked_devices: BTreeSet<(String, String)>,
}

/// What a command did: news for the apps, and what its answer says besides that it worked.
/// Without an answer an event answers later.
struct Done {
    events: Vec<NetworkEvent>,
    answer: Option<Value>,
}

impl Done {
    fn with(answer: Value) -> Self {
        Self {
            events: Vec::new(),
            answer: Some(answer),
        }
    }

    fn later(event: Value) -> Self {
        Self {
            events: vec![event.into()],
            answer: None,
        }
    }
}

impl From<Vec<NetworkEvent>> for Done {
    fn from(events: Vec<NetworkEvent>) -> Self {
        Self {
            events,
            answer: Some(Value::Null),
        }
    }
}

impl From<NetworkEvent> for Done {
    fn from(event: NetworkEvent) -> Self {
        vec![event].into()
    }
}

impl From<()> for Done {
    fn from((): ()) -> Self {
        Vec::new().into()
    }
}

const PAUSE_WAIT: Duration = Duration::from_secs(1);

impl BackendClient {
    pub(crate) fn new(config: BackendConfig) -> Result<Self> {
        let http = Arc::new(Http::new(config.api_url.clone())?);
        let oidc = Oidc::new(
            http.client.clone(),
            &config.issuer,
            config.client_id.clone(),
            &config.scopes,
        )?;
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
        let shutdown = CancellationToken::new();
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                config,
                signed_in: RwLock::new(account::SignedIn::at_start(&shutdown)),
                operations: AsyncRwLock::new(()),
                kept: Mutex::new(Kept {
                    friend_lists,
                    blocked_devices,
                }),
                friends_sync: Mutex::new(()),
                oidc,
                events,
                initialized: AtomicBool::new(false),
                link: Arc::default(),
                calls: terminal_connections::Lines::default(),
                channel_keys: std::sync::Mutex::new(None),
                peers: std::sync::Mutex::new(None),
                update_required: AtomicBool::new(false),
                deleted: std::sync::Mutex::new(None),
                secrets,
                pins: Arc::new(std::sync::Mutex::new(pins)),
                friends_changed: tokio::sync::Notify::new(),
                retry: tokio::sync::Notify::new(),
                signing_in: std::sync::Mutex::new(sign_in::SigningIn {
                    cancel: shutdown.child_token(),
                    page: None,
                }),
                sign_ins: std::sync::Mutex::new(None),
                #[cfg(feature = "host")]
                owner: tokio::sync::watch::channel(None).0,
                shutdown,
            }),
        })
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

    pub(crate) fn ready_event(&self, person: &Identity) -> Value {
        let mut event = json!({
            "type":"auth.ready", "userId":person.user_id, "displayName":person.display_name,
            "enrolled":person.enrolled,
        });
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

    pub(crate) fn events(&self) -> broadcast::Receiver<BackendEvent> {
        self.inner.events.subscribe()
    }

    pub(crate) async fn initialize(&self) -> Result<()> {
        let account = self.account();
        if self.inner.initialized.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        tokio::spawn(self.clone().stay_signed_in());
        let _operation = self.inner.operations.write().await;
        self.still(&account)?;
        let restored = self.restore_saved(&account).await;
        match self.sign_in_kept(restored).await {
            Err(error) if error.unanswered() => {
                tracing::warn!(%error, "saved sign-in was not restored; it will be tried again");
                Ok(())
            }
            result => result,
        }
    }

    /// Renews the token in time, and tries a saved sign-in again that got no answer.
    async fn stay_signed_in(self) {
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        let mut failure = crate::diagnostics::Repeats::new();
        loop {
            let next = async {
                tokio::select! {
                    _ = tick.tick() => {}
                    () = self.inner.retry.notified() => {}
                }
                self.inner.link.until_background(false).await;
            };
            if self
                .inner
                .shutdown
                .run_until_cancelled(next)
                .await
                .is_none()
            {
                return;
            }
            let Ok(_operation) = self.inner.operations.try_write() else {
                continue;
            };
            let result = if self.identity().is_some() {
                self.refresh().await
            } else {
                self.restore_saved(&self.account()).await
            };
            match self.sign_in_kept(result).await {
                Ok(()) => failure.worked(),
                Err(error) if error.user_facing() && failure.new_failure(&error) => {
                    tracing::warn!(%error, "the account was not refreshed; it will be tried again");
                }
                Err(_) => {}
            }
        }
    }

    /// Does what the apps ask. `person` is the account that the owner agreed to befriend.
    pub(crate) async fn execute(
        &self,
        command: &Command,
        person: Option<&str>,
    ) -> Result<BackendReply> {
        let account = self.account();
        match self.dispatch(command, person, &account).await {
            Err(Error::AccountDeleted) => {
                let _operation = self.inner.operations.write().await;
                self.still(&account)?;
                self.sign_in_kept(Err(Error::AccountDeleted)).await?;
                Err(Error::Stale)
            }
            Err(Error::UpdateRequired) => {
                self.update_required();
                Err(Error::UpdateRequired)
            }
            Err(Error::Stale) if matches!(command, Command::Login { .. }) => {
                Err(Error::Text(sign_in::sign_in_cancelled()))
            }
            result => result,
        }
    }

    pub(crate) fn update_required(&self) {
        if !self.inner.update_required.swap(true, Ordering::AcqRel) {
            self.emit_now(json!({"type":"system.updateRequired"}));
        }
    }

    async fn dispatch(
        &self,
        command: &Command,
        person: Option<&str>,
        account: &Arc<Account>,
    ) -> Result<BackendReply> {
        let login = match command {
            Command::Login { .. } => Some(self.sign_in_anew()),
            // These do not wait for the work of the sign-in that they end.
            Command::Logout { .. } | Command::CancelLogin { .. } => {
                account.lifetime.cancel();
                self.stop_signing_in();
                None
            }
            _ => None,
        };
        let perform = async || {
            self.still(account)?;
            let done = self.perform(command, person, login).await?;
            if !matches!(
                command,
                Command::Login { .. }
                    | Command::Logout { .. }
                    | Command::CancelLogin { .. }
                    | Command::DeleteAccount { .. }
            ) {
                self.still(account)?;
            }
            Ok(BackendReply {
                generation: self.generation(),
                user_id: self.identity().map(|identity| identity.user_id),
                events: done.events,
                answer: done.answer,
            })
        };
        // It holds what each of all these commands does.
        let perform = Box::pin(perform());
        if runs_beside_others(command) {
            let _operation = self.inner.operations.read().await;
            perform.await
        } else {
            let _operation = self.inner.operations.write().await;
            perform.await
        }
    }

    async fn perform(
        &self,
        command: &Command,
        person: Option<&str>,
        login: Option<CancellationToken>,
    ) -> Result<Done> {
        Ok(match command {
            Command::Login {
                browser,
                language,
                request_id,
            } => {
                let cancel = login.ok_or(Error::Stale)?;
                self.start_login(*browser, language.as_deref(), request_id, cancel)
                    .await?
                    .map_or_else(|| ().into(), Done::later)
            }
            Command::FinishLogin { url, .. } => self.finish_app_login(url)?.into(),
            Command::Logout { .. } => {
                self.unregister_push_before_sign_out().await;
                self.logout().await?;
                sign_in::signed_out("signedOut").into()
            }
            Command::CancelLogin { .. } => {
                self.logout().await?;
                sign_in::signed_out("cancelled").into()
            }
            Command::DeleteAccount { request_id } => self.delete_account(request_id).await?,
            Command::CancelDeleteAccount { .. } => {
                self.account().state().deletion = None;
                ().into()
            }
            Command::RefreshAuth { .. } => {
                let refreshed = self.refresh().await;
                self.sign_in_kept(refreshed).await?;
                let ready = self
                    .identity()
                    .map(|person| self.ready_event(&person).into());
                ready.into_iter().collect::<Vec<_>>().into()
            }

            Command::RefreshDevices { .. } => self.device_events().await?.into(),
            Command::ResetDevices { .. } => self.reset_devices().await?.into(),
            Command::CancelReset { reset_id, .. } => {
                self.cancel_reset(reset_id).await?;
                self.device_events_after_change().await.into()
            }
            Command::LinkDevice { code, .. } => self.start_link(code.as_deref()).await?,
            Command::CancelDeviceLink { .. } => {
                self.cancel_link().await?;
                let resolved = json!({"type":"devices.link.selfResolved","outcome":"cancelled"});
                NetworkEvent::from(resolved).into()
            }
            Command::OfferDevice { .. } => {
                let link = self.offer_link()?;
                Done::with(json!({"qr":qr_code::rows(&link),"text":link}))
            }
            Command::CancelDeviceOffer { .. } => {
                self.account().state().offer = None;
                let resolved = json!({"type":"devices.link.offerResolved","outcome":"cancelled"});
                NetworkEvent::from(resolved).into()
            }
            Command::CheckDevice { code, .. } => {
                Done::with(json!({"deviceLabel":self.link_label(code).await?}))
            }
            Command::ApproveDevice { code, .. } => {
                let label = self.approve_link(code).await?;
                let mut events = vec![
                    json!({"type":"devices.link.resolved","deviceLabel":label,"outcome":"approved"})
                        .into(),
                ];
                events.extend(self.device_events_after_change().await);
                events.into()
            }
            Command::RevokeDevice { device_id, .. } => {
                self.revoke_device(device_id).await?;
                self.device_events_after_change().await.into()
            }
            Command::CreateRecoveryKey { .. } => {
                let key = self.create_recovery_key().await?;
                Done {
                    events: self.device_events_after_change().await,
                    answer: Some(json!({ "key": key })),
                }
            }
            Command::UseRecoveryKey { key, .. } => self.use_recovery_key(key).await?.into(),
            Command::RegisterPush {
                platform,
                token,
                environment,
                ..
            } => {
                let mut body = json!({"platform":platform,"token":token});
                if let Some(environment) = environment {
                    body["environment"] = json!(environment);
                }
                self.register_push(body).await?.into()
            }
            Command::UnregisterPush { .. } => self.unregister_push().await?.into(),

            Command::RefreshFriends { .. } => NetworkEvent::from(self.friend_event().await?).into(),
            Command::FriendInvite { .. } => Done::with(self.friend_invite().await?),
            Command::ReportFriend { username, note, .. } => {
                self.report_friend(username, note).await?.into()
            }
            Command::Befriend { .. }
            | Command::AcceptFriend { .. }
            | Command::RejectFriend { .. }
            | Command::CancelFriend { .. }
            | Command::RemoveFriend { .. }
            | Command::BlockFriend { .. }
            | Command::UnblockFriend { .. }
            | Command::TrustFriend { .. }
            | Command::VerifyFriend { .. } => self.change_friend(command, person).await?,

            Command::ListSessions { .. } => self.session_event().await?.into(),
            Command::MarkSession {
                session_id, unread, ..
            } => {
                self.mark(Marked::Session(named(session_id)?), *unread)
                    .await?;
                self.session_event().await?.into()
            }
            #[cfg(feature = "host")]
            Command::ShareSession {
                user_ids,
                expected_user_ids,
                ..
            } => {
                self.set_shares(command, expected_user_ids, user_ids)
                    .await?;
                self.session_event().await?.into()
            }
            Command::LeaveSession { .. }
            | Command::HideSession { .. }
            | Command::CloseSession { .. }
            | Command::RenameSession { .. }
            | Command::AttachSession { .. } => self.change_session(command).await?,

            Command::ListProjects { .. } => NetworkEvent::from(self.project_list().await?).into(),
            Command::OpenProject { project_id, .. } => {
                Done::with(self.open_project(named(project_id)?).await?)
            }
            Command::ActInProject {
                request_id,
                project_id,
                action,
            } => {
                self.act_in_project(named(project_id)?, request_id, action.clone())
                    .await?
            }
            Command::CreateProject { .. }
            | Command::RenameProject { .. }
            | Command::DeleteProject { .. }
            | Command::MarkProject { .. }
            | Command::InviteProject { .. }
            | Command::AcceptProject { .. }
            | Command::RejectProject { .. }
            | Command::RemoveProjectMember { .. }
            | Command::LeaveProject { .. } => {
                self.change_project(command).await?;
                NetworkEvent::from(self.project_list().await?).into()
            }
            _ => return Err(unsupported()),
        })
    }

    /// Waits until no command changes the sign-in, the devices or the friends, and holds them
    /// back. Fails when another sign-in took its place meanwhile.
    async fn settled(&self) -> Result<RwLockReadGuard<'_, ()>> {
        let account = self.account();
        let operation = self.inner.operations.read().await;
        self.still(&account)?;
        Ok(operation)
    }

    fn emit_as(&self, credentials: &Credentials, event: impl Into<NetworkEvent>) {
        self.emit(
            credentials.account.number,
            Some(credentials.user_id.clone()),
            event.into(),
        );
    }

    /// Tells it in the name of whoever is signed in now.
    fn emit_now(&self, event: impl Into<NetworkEvent>) {
        let user = self.identity().map(|identity| identity.user_id);
        self.emit(self.generation(), user, event.into());
    }

    fn emit(&self, generation: u64, user_id: Option<String>, event: NetworkEvent) {
        let _outcome = self.inner.events.send(BackendEvent {
            generation,
            user_id,
            event,
        });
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
        let account = self.account();
        self.renew_token().await?;
        self.still(&account)?;
        terminal_connections::connect_remote(self.clone(), self.credentials()?, id).await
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

fn runs_beside_others(command: &Command) -> bool {
    let area = command.operation().split('.').next();
    matches!(area, Some("session" | "project" | "push"))
        || matches!(command, Command::RefreshFriends { .. })
}

fn unsupported() -> Error {
    invalid("Unsupported network command.")
}

/// The id that an app sent.
fn named(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id).map_err(|_| invalid("Invalid identity."))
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
pub(crate) use account::Account;
mod deletion;
pub(crate) use deletion::DELETION_LIFE;
mod device_identity;
mod enrollment;
mod friends;
pub(crate) use friends::shareable;
mod notifications;
mod projects;
#[cfg(test)]
pub(crate) use projects::NotesServer;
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
mod sign_in;
pub(crate) use sign_in::{SIGN_IN_LIFE, SignIn};
#[cfg(test)]
mod tests;
