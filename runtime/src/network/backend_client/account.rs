//! What belongs to one sign-in, how its token is renewed, and how it ends.

use std::sync::{MutexGuard, PoisonError, RwLockReadGuard, RwLockWriteGuard};

use super::*;
use crate::protocol::AuthRestoringReason;

const ENROLLMENT_CHECK_MS: u64 = 5 * 60 * 1000;
const RENEW_BEFORE_MS: u64 = 60_000;

/// What belongs to one sign-in. A sign-out ends it and puts a new one in its place, so what still
/// runs for it writes into an object that nobody reads.
pub(crate) struct Account {
    /// The runtime knows the sign-in by this number.
    pub(crate) number: u64,
    /// Ends with the sign-in, and when Kodosi stops.
    pub(crate) lifetime: CancellationToken,
    pub(super) projects: Mutex<projects::ProjectCache>,
    /// Whoever renews the tokens holds them until they are saved.
    pub(super) tokens: Mutex<Option<KeptTokens>>,
    state: std::sync::Mutex<AccountState>,
}

/// Held for a moment only, and no other lock is taken under it.
pub(super) struct AccountState {
    /// The server said whether this device is approved.
    pub(super) settled: bool,
    pub(super) saved: SavedSignIn,
    enrollment_checked: u64,
    /// The server knows the open connections by the token before.
    renewed: bool,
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
pub(super) enum SavedSignIn {
    /// It is in use, or there is none.
    Settled,
    Waits(Option<AuthRestoringReason>),
}

pub(super) struct KeptTokens {
    tokens: Tokens,
    saved: bool,
    failed: bool,
}

impl KeptTokens {
    pub(super) const fn saved(tokens: Tokens) -> Self {
        Self {
            tokens,
            saved: true,
            failed: false,
        }
    }
}

/// The account is there before its person is known.
pub(super) struct SignedIn {
    account: Arc<Account>,
    credentials: Option<Credentials>,
}

impl SignedIn {
    pub(super) fn at_start(stops: &CancellationToken) -> Self {
        Self {
            account: Account::new(1, stops, SavedSignIn::Waits(None)),
            credentials: None,
        }
    }
}

impl Account {
    fn new(number: u64, stops: &CancellationToken, saved: SavedSignIn) -> Arc<Self> {
        let lifetime = stops.child_token();
        Arc::new(Self {
            number,
            projects: Mutex::default(),
            tokens: Mutex::new(None),
            state: std::sync::Mutex::new(AccountState {
                settled: false,
                saved,
                enrollment_checked: 0,
                renewed: false,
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

    pub(super) fn oidc(&self) -> Result<Oidc> {
        Ok(Oidc::new(
            self.inner.http.client.clone(),
            &self.inner.config.issuer,
            self.inner.config.client_id.clone(),
            &self.inner.config.scopes,
        )?
        .with_cache(Arc::clone(&self.inner.oidc_discovery)))
    }

    /// Renews the token shortly before it ends. Others who need it wait for the same renewal.
    pub(super) async fn renew_token(&self) -> Result<()> {
        let account = self.credentials()?.account;
        let mut kept = account.tokens.lock().await;
        account.check()?;
        let Some(kept) = kept.as_mut() else {
            return Ok(());
        };
        if kept.tokens.expires_at <= identity::now_ms() + RENEW_BEFORE_MS {
            let tokens = self.oidc()?.refresh(&kept.tokens).await?;
            let token = Zeroizing::new(tokens.access_token.clone());
            self.update_credentials(&account, |current| current.token = token)?;
            account.state().renewed = true;
            (kept.tokens, kept.saved) = (tokens, false);
        }
        if kept.saved {
            return Ok(());
        }
        let text = Zeroizing::new(serde_json::to_string(&kept.tokens)?);
        let saving = self
            .inner
            .secrets
            .run(account.lifetime.clone(), move |store| {
                store.store("tokens", &text)
            })
            .await;
        account.check()?;
        match saving {
            Ok(()) => (kept.saved, kept.failed) = (true, false),
            Err(error @ (Error::Stale | Error::Closed)) => return Err(error),
            Err(error) => {
                if !std::mem::replace(&mut kept.failed, true) {
                    tracing::warn!(%error, "the renewed sign-in was not saved; it is used and saved later");
                }
            }
        }
        Ok(())
    }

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
        if account.tokens.lock().await.is_none() {
            return Ok(());
        }
        self.renew_token().await?;
        if account.state().renewed {
            let renewed = self.credentials()?;
            if renewed.enrolled {
                renewed
                    .device()
                    .tell(Method::POST, "api/me/connections/renew", Value::Null)
                    .await?;
            }
            account.state().renewed = false;
        }
        let now = identity::now_ms();
        if now.saturating_sub(account.state().enrollment_checked) >= ENROLLMENT_CHECK_MS {
            if let Err(error) = self.ensure_enrolled().await {
                if !error.unanswered() {
                    account.suspend_transports();
                }
                return Err(error);
            }
            account.state().enrollment_checked = now;
            if self.credentials()?.enrolled != credentials.enrolled {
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

    /// Ends the sign-in. Its saved tokens stay when Kodosi only stops.
    async fn retire(&self, erase_tokens: bool) -> Result<()> {
        #[cfg(feature = "host")]
        self.inner.owner.send_replace(None);
        let ended = {
            let mut now = self.signed_in_to_change();
            now.account.lifetime.cancel();
            let number = now.account.number + 1;
            let next = SignedIn {
                account: Account::new(number, &self.inner.shutdown, SavedSignIn::Settled),
                credentials: None,
            };
            std::mem::replace(&mut *now, next)
        };
        self.signing_in().page = None;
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
        #[cfg(feature = "host")]
        if let Some(credentials) = ended.credentials {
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
        self.retire(true).await
    }

    pub(super) async fn forget_deleted_account(&self) -> Result<()> {
        let user = self.person().map(|credentials| credentials.user_id);
        self.logout().await?;
        if let Ok(mut deleted) = self.inner.deleted.lock() {
            deleted.clone_from(&user);
        }
        if let Some(user) = user {
            self.inner
                .secrets
                .run(CancellationToken::new(), move |store| {
                    DeviceKeys::forget(store, &user)
                })
                .await?;
        }
        Ok(())
    }

    pub(crate) async fn shutdown(&self) {
        self.inner.shutdown.cancel();
        let _operation = self.inner.operations.write().await;
        let _outcome = self.retire(false).await;
    }

    /// Signs this person in without a server.
    #[cfg(test)]
    pub(crate) fn sign_in_as(&self, user: &str, keys: impl Into<Arc<DeviceKeys>>) -> Credentials {
        let credentials = Credentials {
            http: Arc::clone(&self.inner.http),
            account: self.account(),
            user_id: user.to_owned(),
            display_name: "You".to_owned(),
            token: Zeroizing::new("token".to_owned()),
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

    /// Forgets the person without a sign-out.
    #[cfg(all(test, feature = "host"))]
    pub(crate) fn assume_nobody(&self) {
        self.signed_in_to_change().credentials = None;
    }
}
