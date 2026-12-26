//! What belongs to one sign-in, how its token is renewed, and how it ends.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, MutexGuard, PoisonError, RwLockReadGuard, RwLockWriteGuard},
    time::Duration,
};

use reqwest::Method;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    BackendClient, device_identity, enrollment,
    pass::{Office, Over, Pass},
    projects,
};
use crate::{
    identity::{keys::DeviceKeys, storage::Secrets},
    network::{
        AccountNews, Error, Identity, Result,
        http::Credentials,
        wire::{self, SessionDto},
    },
    text::Text,
};

#[cfg(test)]
use crate::identity::oidc::Tokens;
#[cfg(feature = "host")]
use crate::network::terminal_connections;

const ENROLLMENT_CHECK_MS: u64 = 5 * 60 * 1000;

/// What belongs to one sign-in. A sign-out ends it and puts a new one in its place, so what still
/// runs for it writes into an object that nobody reads.
pub(crate) struct Account {
    /// The runtime knows the sign-in by this number.
    pub(crate) number: u64,
    /// Ends with the sign-in, and when Kodosi stops.
    pub(crate) lifetime: CancellationToken,
    pub(crate) pass: Pass,
    pub(super) projects: Mutex<projects::ProjectCache>,
    state: std::sync::Mutex<AccountState>,
    /// The sign-in before this one, when it ended by itself.
    before: Option<Ended>,
}

/// A sign-in that nobody ended here.
#[derive(Clone)]
pub(crate) struct Ended {
    pub(crate) over: Over,
    pub(crate) user: Option<String>,
}

/// Held for a moment only, and no other lock is taken under it.
pub(super) struct AccountState {
    /// The server said whether this device is approved.
    pub(super) settled: bool,
    pub(super) saved: SavedSignIn,
    enrollment_checked: u64,
    pub(super) link: Option<enrollment::PendingLink>,
    pub(super) offer: Option<enrollment::PendingOffer>,
    pub(super) deletion: Option<tokio::time::Instant>,
    /// The connection of this device to the server.
    pub(super) notices: Option<CancellationToken>,
    views: CancellationToken,
    pub(super) changed_friends: BTreeSet<String>,
    #[cfg(feature = "host")]
    pub(super) friend_misses: BTreeMap<String, tokio::time::Instant>,
    pub(super) identities: BTreeMap<String, device_identity::KeptIdentity>,
    pub(super) sessions: BTreeMap<Uuid, SessionDto>,
    #[cfg(feature = "host")]
    pub(super) publications: BTreeMap<Uuid, Arc<terminal_connections::Publication>>,
}

/// The sign-in that this device saved.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedSignIn {
    /// It is in use, or there is none.
    Settled,
    /// It is on its way, and may wait for this.
    Waits(Option<Waits>),
}

pub(crate) use crate::protocol::Waits;

/// The account is there before its person is known.
pub(super) struct SignedIn {
    account: Arc<Account>,
    credentials: Option<Credentials>,
}

impl SignedIn {
    pub(super) fn at_start(office: Office, stops: &CancellationToken) -> Self {
        Self {
            account: Account::new(1, office, stops, SavedSignIn::Waits(None), None),
            credentials: None,
        }
    }
}

impl Account {
    fn new(
        number: u64,
        office: Office,
        stops: &CancellationToken,
        saved: SavedSignIn,
        before: Option<Ended>,
    ) -> Arc<Self> {
        let lifetime = stops.child_token();
        Arc::new(Self {
            number,
            pass: Pass::new(office, lifetime.clone()),
            projects: Mutex::default(),
            state: std::sync::Mutex::new(AccountState {
                settled: false,
                saved,
                enrollment_checked: 0,
                link: None,
                offer: None,
                deletion: None,
                notices: None,
                views: lifetime.child_token(),
                changed_friends: BTreeSet::new(),
                #[cfg(feature = "host")]
                friend_misses: BTreeMap::new(),
                identities: BTreeMap::new(),
                sessions: BTreeMap::new(),
                #[cfg(feature = "host")]
                publications: BTreeMap::new(),
            }),
            lifetime,
            before,
        })
    }

    pub(super) fn state(&self) -> MutexGuard<'_, AccountState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn check(&self) -> Result<()> {
        (!self.lifetime.is_cancelled()).ok_or(Error::Stale)
    }

    /// The lifetime of a view of another computer. It ends when this device loses its approval.
    pub(crate) fn view(&self) -> CancellationToken {
        self.state().views.child_token()
    }

    /// Ends the views, and has each shared session look at its viewers again.
    pub(super) fn suspend_transports(&self) {
        let mut state = self.state();
        #[cfg(feature = "host")]
        for publication in state.publications.values() {
            publication.invalidate();
        }
        std::mem::replace(&mut state.views, self.lifetime.child_token()).cancel();
    }
}

impl BackendClient {
    fn signed_in(&self) -> RwLockReadGuard<'_, SignedIn> {
        self.inner
            .signed_in
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn signed_in_to_change(&self) -> RwLockWriteGuard<'_, SignedIn> {
        self.inner
            .signed_in
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn account(&self) -> Arc<Account> {
        Arc::clone(&self.signed_in().account)
    }

    /// Why nobody is signed in any more, unless the person wanted it.
    pub(crate) fn ended(&self) -> Option<Ended> {
        self.signed_in().account.before.clone()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.signed_in().account.number
    }

    /// Fails when another sign-in took the place of this one.
    pub(super) fn still(&self, account: &Arc<Account>) -> Result<()> {
        (Arc::ptr_eq(&self.signed_in().account, account) && !self.inner.shutdown.is_cancelled())
            .ok_or(Error::Stale)
    }

    pub(crate) fn identity(&self) -> Option<Identity> {
        let now = self.signed_in();
        let credentials = now.credentials.as_ref()?;
        let settled = now.account.state().settled;
        settled.then(|| credentials.identity())
    }

    /// Why this device is not a trusted one any more.
    pub(crate) fn notice(&self) -> Option<Text> {
        self.signed_in().credentials.as_ref()?.notice.clone()
    }

    /// The person who signed in, also while their sign-out runs.
    pub(super) fn person(&self) -> Option<Credentials> {
        self.signed_in().credentials.clone()
    }

    pub(crate) fn credentials(&self) -> Result<Credentials> {
        let credentials = self.person().ok_or(Error::SignedOut)?;
        credentials.account.check()?;
        Ok(credentials)
    }

    /// Names the person of the sign-in.
    pub(super) fn sign_in(&self, credentials: Credentials) -> Result<()> {
        let mut now = self.signed_in_to_change();
        credentials.account.check()?;
        Arc::ptr_eq(&now.account, &credentials.account).ok_or(Error::Stale)?;
        now.credentials = Some(credentials);
        Ok(())
    }

    pub(super) fn update_credentials<T>(
        &self,
        account: &Arc<Account>,
        apply: impl FnOnce(&mut Credentials) -> T,
    ) -> Result<T> {
        let mut now = self.signed_in_to_change();
        account.check()?;
        now.credentials
            .as_mut()
            .filter(|current| Arc::ptr_eq(&current.account, account))
            .map(apply)
            .ok_or(Error::Stale)
    }

    /// Renews the pass in time, and tells the server, which ends a connection together with its pass.
    pub(super) async fn renew_in_time(&self) -> Result<()> {
        let credentials = self.credentials()?;
        let pass = &credentials.account.pass;
        pass.renew(None).await?;
        if pass.take_untold() && credentials.enrolled {
            let telling =
                credentials
                    .device()
                    .tell(Method::POST, "api/me/connections/renew", Value::Null);
            // The server does not know this device any more. What `refresh` finds says why.
            match telling.await {
                Err(Error::Backend { status: 403, .. }) => {}
                result => result.inspect_err(|_| pass.still_untold())?,
            }
        }
        Ok(())
    }

    /// Looks whether everything that belongs to the sign-in is in order.
    pub(super) async fn refresh(&self) -> Result<()> {
        let account = self.account();
        if !account.state().settled {
            {
                let mut state = account.state();
                if state.saved == SavedSignIn::Settled {
                    state.saved = SavedSignIn::Waits(None);
                }
            }
            return self.restore_saved(&account).await;
        }
        let credentials = self.credentials()?;
        let now = crate::clock::now_ms();
        if now.saturating_sub(account.state().enrollment_checked) >= ENROLLMENT_CHECK_MS {
            if let Err(error) = self.ensure_enrolled().await {
                if !error.unanswered() {
                    account.suspend_transports();
                }
                return Err(error);
            }
            let current = self.credentials()?;
            // A server with a new database takes the pass and has another account for it. The saved
            // sign-in then enters that one as at a start.
            if current.notice.is_some() {
                let profile: Value = current.person().get("api/me").await?;
                account.check()?;
                if wire::text(&profile, "id")? != current.user_id {
                    self.leave(SavedSignIn::Waits(None), None);
                    self.emit_now(AccountNews::Changed);
                    self.inner.look.notify_one();
                    return Ok(());
                }
            }
            account.state().enrollment_checked = now;
            if current.enrolled != credentials.enrolled {
                for event in self.enrollment_events().await? {
                    self.emit_as(&credentials, event);
                }
            }
        }
        account.check()?;
        self.reconcile_device_removals().await?;
        #[cfg(feature = "host")]
        self.reconcile_shares().await?;
        Ok(())
    }

    /// Puts a new sign-in in the place of this one, whose work ends with that.
    fn leave(&self, saved: SavedSignIn, over: Option<Over>) -> SignedIn {
        #[cfg(feature = "host")]
        self.inner.owner.send_replace(None);
        let ended = {
            let mut now = self.signed_in_to_change();
            now.account.lifetime.cancel();
            let user = now
                .credentials
                .as_ref()
                .map(|person| person.user_id.clone());
            let next = Account::new(
                now.account.number + 1,
                now.account.pass.office().clone(),
                &self.inner.shutdown,
                saved,
                over.map(|over| Ended { over, user }),
            );
            let next = SignedIn {
                account: next,
                credentials: None,
            };
            std::mem::replace(&mut *now, next)
        };
        self.signing_in().page = None;
        ended
    }

    /// Ends the sign-in. `over` says why, unless the person or Kodosi ends it. The saved tokens
    /// stay when Kodosi only stops.
    async fn retire(&self, erase_tokens: bool, over: Option<Over>) -> Result<()> {
        let ended = self.leave(SavedSignIn::Settled, over);
        let result = if erase_tokens {
            let secrets = &self.inner.secrets;
            let deletion = secrets.run(CancellationToken::new(), |store| store.delete("tokens"));
            tokio::time::timeout(Duration::from_secs(3), deletion)
                .await
                .unwrap_or_else(|_| {
                    Err(Error::Text(text!(
                        "Credential deletion is still waiting for the system store."
                    )))
                })
        } else {
            Ok(())
        };
        // What is shared stays when the sign-in ended by itself. The person will sign in again.
        #[cfg(feature = "host")]
        if over.is_none()
            && let Some(credentials) = ended.credentials
        {
            Self::delete_publications(&credentials).await;
        }
        #[cfg(feature = "phone")]
        drop(ended);
        result
    }

    #[cfg(feature = "host")]
    async fn delete_publications(credentials: &Credentials) {
        use futures_util::{StreamExt as _, stream};
        let publications = std::mem::take(&mut credentials.account.state().publications);
        let pending = stream::iter(publications.into_values())
            .map(|publication| async move {
                let info = publication.sharing.read().await.local.clone();
                let path = format!(
                    "api/sessions/{}?incarnationId={}",
                    info.session_id, info.incarnation_id
                );
                let leaving = credentials.leaving();
                leaving.tell(Method::DELETE, &path, Value::Null).await
            })
            .buffer_unordered(8)
            .for_each(|result| async move {
                if let Err(error) = result {
                    tracing::warn!(%error, "remote publication cleanup was not confirmed");
                }
            });
        if tokio::time::timeout(Duration::from_secs(6), pending)
            .await
            .is_err()
        {
            tracing::warn!("remote publication cleanup timed out");
        }
    }

    pub(super) async fn logout(&self) -> Result<()> {
        self.retire(true, None).await
    }

    /// Ends the sign-in that is over.
    pub(super) async fn end_sign_in(&self, account: &Account) -> Result<()> {
        // A deleted account is not renewed either. The server knows which of the two it is.
        if account.pass.over() == Some(Over::Ended)
            && account.state().deletion.is_some()
            && let Err(error) = self.deleted().await
        {
            tracing::debug!(%error, "whether the account is deleted was not read");
        }
        let Some(over) = account.pass.over() else {
            return Ok(());
        };
        tracing::warn!(why = %over.text(), "the sign-in ended");
        let retired = self.retire(true, Some(over)).await;
        self.emit_now(AccountNews::Changed);
        retired?;
        if let Some(Ended {
            over: Over::Deleted,
            user: Some(user),
        }) = self.ended()
        {
            let secrets = &self.inner.secrets;
            let forgetting = move |store: &Secrets| DeviceKeys::forget(store, &user);
            secrets.run(CancellationToken::new(), forgetting).await?;
        }
        Ok(())
    }

    pub(crate) async fn shutdown(&self) {
        self.inner.shutdown.cancel();
        let _operation = self.inner.operations.write().await;
        let _outcome = self.retire(false, None).await;
    }

    /// Signs this person in without a server.
    #[cfg(test)]
    pub(crate) fn sign_in_as(&self, user: &str, keys: impl Into<Arc<DeviceKeys>>) -> Credentials {
        let account = self.account();
        let tokens = Tokens {
            access_token: "token".to_owned().into(),
            refresh_token: None,
            expires_at: u64::MAX,
        };
        account.pass.take(tokens, true);
        let credentials = Credentials {
            http: Arc::clone(&self.inner.http),
            account,
            user_id: user.to_owned(),
            display_name: "You".to_owned(),
            keys: keys.into(),
            enrolled: true,
            notice: None,
        };
        self.sign_in(credentials.clone()).expect("a sign-in");
        credentials
    }

    #[cfg(test)]
    pub(crate) fn assume_identity(&self, identity: Identity) {
        let mut keys = DeviceKeys::generate().expect("device keys");
        keys.device_id = identity.device_id;
        let account = self.sign_in_as(&identity.user_id, keys).account;
        account.state().settled = true;
        self.update_credentials(&account, |current| {
            current.display_name = identity.display_name;
            current.enrolled = identity.enrolled;
        })
        .expect("a sign-in");
    }

    /// Ends the sign-in as if the sign-in service renewed it no more.
    #[cfg(all(test, feature = "host"))]
    pub(crate) async fn assume_ended(&self) {
        let retired = self.retire(true, Some(Over::Ended)).await;
        retired.expect("a sign-in that ended");
    }

    /// Forgets the person without a sign-out.
    #[cfg(all(test, feature = "host"))]
    pub(crate) fn assume_nobody(&self) {
        self.signed_in_to_change().credentials = None;
    }
}
