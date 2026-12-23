//! Signing in with the system browser, the app's own page or a code, and with what this device saved.

use std::sync::{MutexGuard, PoisonError};

use super::{
    account::{Account, KeptTokens, SavedSignIn},
    *,
};
use crate::protocol::{AuthRequiredReason, AuthRestoringReason, ErrorCause, SignInBrowser};

pub(crate) const SIGN_IN_LIFE: Duration = Duration::from_mins(15);

/// Asks the owner in the app whether this account may sign in here.
pub(crate) struct SignIn {
    pub(crate) user_id: String,
    pub(crate) handle: String,
    pub(crate) request_id: String,
    pub(crate) reply: oneshot::Sender<Result<()>>,
}

/// The sign-in that runs. A new one, a cancel and a sign-out end it together with its page.
pub(super) struct SigningIn {
    pub(super) cancel: CancellationToken,
    pub(super) page: Option<AppLogin>,
}

/// A sign-in page that the app shows itself.
pub(super) struct AppLogin {
    login: BrowserLogin,
    account: Arc<Account>,
    until: tokio::time::Instant,
    request: String,
}

impl BackendClient {
    pub(super) fn signing_in(&self) -> MutexGuard<'_, SigningIn> {
        self.inner
            .signing_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stop_signing_in(&self) {
        let mut signing_in = self.signing_in();
        signing_in.cancel.cancel();
        signing_in.page = None;
    }

    /// Ends the sign-in that runs. The new one gets the token that is returned.
    pub(super) fn sign_in_anew(&self) -> CancellationToken {
        let mut signing_in = self.signing_in();
        signing_in.cancel.cancel();
        *signing_in = SigningIn {
            cancel: self.inner.shutdown.child_token(),
            page: None,
        };
        signing_in.cancel.clone()
    }

    pub(super) async fn restore_saved(&self, account: &Arc<Account>) -> Result<()> {
        self.still(account)?;
        if self.identity().is_some() || account.state().saved == SavedSignIn::Settled {
            return Ok(());
        }
        let cancel = self.signing_in().cancel.clone();
        let saved = match self
            .inner
            .secrets
            .run(cancel.clone(), |store| store.load("tokens"))
            .await
        {
            Ok(saved) => saved,
            Err(error) => {
                if !matches!(error, Error::Busy | Error::Stale | Error::Closed) {
                    self.restoring(account, AuthRestoringReason::Unreadable);
                }
                return Err(error);
            }
        };
        let Some(saved) = saved else {
            account.state().saved = SavedSignIn::Settled;
            self.emit_now(signed_out(AuthRequiredReason::SignedOut));
            return Ok(());
        };
        let restored = async {
            let mut tokens: Tokens = serde_json::from_str(&saved).map_err(|_| {
                tracing::warn!("the saved sign-in is damaged; a new sign-in replaces it");
                Error::SignedOut
            })?;
            if tokens.expires_at <= identity::now_ms() + 60_000 {
                tokens = self.inner.oidc.refresh(&tokens).await?;
            }
            let entered = self.finish_login(account, tokens.clone(), &cancel).await;
            if !entered.as_ref().is_err_and(Error::refuses_token) {
                return entered;
            }
            let tokens = self.inner.oidc.refresh(&tokens).await?;
            self.finish_login(account, tokens, &cancel).await
        }
        .await;
        match &restored {
            Ok(()) => account.state().saved = SavedSignIn::Settled,
            Err(error) => {
                if let Some(reason) = waits_for(error) {
                    self.restoring(account, reason);
                }
            }
        }
        restored
    }

    fn restoring(&self, account: &Account, reason: AuthRestoringReason) {
        if reason == AuthRestoringReason::UpdateRequired {
            self.update_required();
        }
        let waits = SavedSignIn::Waits(Some(reason));
        if std::mem::replace(&mut account.state().saved, waits) != waits {
            self.emit_now(self.restoring_notice(reason));
        }
    }

    fn restoring_notice(&self, reason: AuthRestoringReason) -> EventBody {
        let (credential_store, credential_folder) = self.credential_place();
        EventBody::AuthRestoring {
            reason,
            credential_store,
            credential_folder,
        }
    }

    pub(crate) fn saved_sign_in(&self) -> SavedSignIn {
        self.account().state().saved
    }

    pub(crate) fn restoring_event(&self) -> Option<EventBody> {
        let SavedSignIn::Waits(reason) = self.saved_sign_in() else {
            return None;
        };
        Some(reason.map_or(EventBody::AuthFinalizing {}, |reason| {
            self.restoring_notice(reason)
        }))
    }

    async fn finish_login(
        &self,
        account: &Arc<Account>,
        tokens: Tokens,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let profile = self.profile(&tokens).await?;
        let user = wire::text(&profile, "id")?.to_owned();
        self.still(account)?;
        let secrets = &self.inner.secrets;
        let key_user = user.clone();
        let keys = secrets
            .run(cancel.clone(), move |store| {
                DeviceKeys::load_or_create(store, &key_user)
            })
            .await?;
        let saved = Zeroizing::new(serde_json::to_string(&tokens)?);
        secrets
            .run(cancel.clone(), move |store| store.store("tokens", &saved))
            .await?;
        let credentials = Credentials {
            http: Arc::clone(&self.inner.http),
            account: Arc::clone(account),
            user_id: user,
            display_name: profile
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("You")
                .to_owned(),
            token: Zeroizing::new(tokens.access_token.clone()),
            keys: Arc::new(keys),
            enrolled: false,
            notice: None,
        };
        if cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        self.sign_in(credentials.clone())?;
        *account.tokens.lock().await = Some(KeptTokens::saved(tokens));
        self.ensure_enrolled().await?;
        let ready = self.ready_event(&self.credentials()?.identity());
        self.emit_as(&credentials, ready);
        for event in self.device_events().await? {
            self.emit_as(&credentials, event);
        }
        if self.credentials()?.enrolled {
            self.emit_as(&credentials, self.session_event().await?);
        }
        Ok(())
    }

    pub(super) async fn complete_login(
        &self,
        account: Arc<Account>,
        tokens: impl Future<Output = Result<Tokens>>,
        cancel: CancellationToken,
        request: String,
    ) {
        let complete = async {
            self.still(&account)?;
            let tokens = tokens.await?;
            self.still(&account)?;
            self.may_sign_in(&tokens, &request).await?;
            let _operation = self.inner.operations.write().await;
            self.still(&account)?;
            self.emit_now(EventBody::AuthFinalizing {});
            self.finish_login(&account, tokens, &cancel).await
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(Error::Stale),
            () = account.lifetime.cancelled() => Err(Error::Stale),
            result = complete => result,
        };
        if self.inner.shutdown.is_cancelled() || matches!(result, Err(Error::Closed)) {
            return;
        }
        let operation = "auth.login.start";
        let answer = match result {
            Ok(()) => EventBody::done(&request, operation),
            Err(error) if error.user_facing() && !cancel.is_cancelled() => {
                let declined = matches!(error, Error::NotAllowed(_));
                let cause = declined.then_some(ErrorCause::Declined);
                EventBody::failed(&request, operation, error.text(), cause)
            }
            Err(_) => EventBody::failed(&request, operation, sign_in_cancelled(), None),
        };
        self.emit_now(answer);
    }

    pub(crate) fn hear_sign_ins(&self) -> mpsc::Receiver<SignIn> {
        let (sender, receiver) = mpsc::channel(1);
        *self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(sender);
        receiver
    }

    async fn profile(&self, tokens: &Tokens) -> Result<Value> {
        let http = &self.inner.http;
        http.bearer(Method::GET, "api/me", &tokens.access_token, Value::Null)
            .await
    }

    async fn may_sign_in(&self, tokens: &Tokens, request: &str) -> Result<()> {
        let Some(sign_ins) = self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Ok(());
        };
        let profile = self.profile(tokens).await?;
        let (reply, answer) = oneshot::channel();
        let asking = SignIn {
            user_id: wire::text(&profile, "id")?.to_owned(),
            handle: profile
                .get("handle")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            request_id: request.to_owned(),
            reply,
        };
        sign_ins.send(asking).await.map_err(|_| Error::Closed)?;
        answer.await.map_err(|_| Error::Stale)?
    }

    /// Signs the old account out only once the sign-in service showed its page or its code. The
    /// new account is the one that the answer signs in.
    async fn challenge<T>(
        &self,
        cancel: &CancellationToken,
        prepare: impl Future<Output = Result<T>>,
    ) -> Result<(T, Arc<Account>)> {
        let challenge = cancel
            .run_until_cancelled(prepare)
            .await
            .ok_or(Error::Stale)??;
        // Finish retiring the old account even if cancellation arrives during cleanup.
        self.logout().await?;
        if cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok((challenge, self.account()))
    }

    /// The event that shows the page or the code, unless the saved sign-in came back.
    pub(super) async fn start_login(
        &self,
        browser: Option<SignInBrowser>,
        language: Option<&str>,
        request: &str,
        cancel: CancellationToken,
    ) -> Result<Option<EventBody>> {
        let before = self.account();
        if before.state().saved != SavedSignIn::Settled {
            let restored = cancel
                .run_until_cancelled(self.restore_saved(&before))
                .await
                .ok_or(Error::Stale)?;
            // The new sign-in takes the place of one that the server refuses.
            if !restored.as_ref().is_err_and(Error::refuses_token) {
                self.sign_in_kept(restored).await?;
            }
            if self.identity().is_some() {
                return Ok(None);
            }
        }
        let oidc = &self.inner.oidc;
        let this = self.clone();
        let request = request.to_owned();
        let listener = match browser {
            None => {
                let (login, account) = self.challenge(&cancel, oidc.start()).await?;
                let event = EventBody::AuthDeviceCode {
                    request_id: request.clone(),
                    user_code: login.user_code.clone(),
                    verification_uri: login.code_page(),
                };
                tokio::spawn(async move {
                    let tokens = this.inner.oidc.poll(login);
                    this.complete_login(account, tokens, cancel, request).await;
                });
                return Ok(Some(event));
            }
            Some(SignInBrowser::System) => Some(Loopback::bind().await?),
            Some(SignInBrowser::App) => None,
        };
        let redirect = listener
            .as_ref()
            .map_or(APP_REDIRECT, Loopback::redirect_uri);
        let language = language.map_or_default(crate::text::Language::of);
        let (login, account) = self
            .challenge(&cancel, oidc.browser(redirect, language))
            .await?;
        let event = EventBody::AuthBrowser {
            request_id: request.clone(),
            url: login.page.clone(),
        };
        if let Some(listener) = listener {
            tokio::spawn(async move {
                let tokens = async {
                    let (answer, stream) =
                        tokio::time::timeout(SIGN_IN_LIFE, listener.answer(&login))
                            .await
                            .map_err(|_| took_too_long())??;
                    let tokens = this.inner.oidc.redeem(&login, &answer).await;
                    let outcome = tokens.as_ref().map(|_| ()).map_err(Error::text);
                    loopback::finish(stream, outcome, language).await;
                    tokens
                };
                this.complete_login(account, tokens, cancel, request).await;
            });
        } else {
            let mut signing_in = self.signing_in();
            if cancel.is_cancelled() {
                return Err(Error::Stale);
            }
            signing_in.page = Some(AppLogin {
                login,
                account,
                until: tokio::time::Instant::now() + SIGN_IN_LIFE,
                request,
            });
        }
        Ok(Some(event))
    }

    /// Takes the address that the page of the app ended with.
    pub(super) fn finish_app_login(&self, answer: &str) -> Result<()> {
        let answer = reqwest::Url::parse(answer)
            .map_err(|_| invalid("The sign-in answer is not an address."))?;
        let (page, cancel) = {
            let mut signing_in = self.signing_in();
            let page = signing_in.page.take_if(|page| page.login.owns(&answer));
            let page =
                page.ok_or_else(|| invalid("This answer does not belong to the sign-in."))?;
            (page, signing_in.cancel.clone())
        };
        if tokio::time::Instant::now() > page.until {
            return Err(took_too_long());
        }
        let this = self.clone();
        tokio::spawn(async move {
            let tokens = this.inner.oidc.redeem(&page.login, &answer);
            this.complete_login(page.account, tokens, cancel, page.request)
                .await;
        });
        Ok(())
    }

    /// Signs out when an answer of the server says that the sign-in is over.
    pub(super) async fn sign_in_kept(&self, result: Result<()>) -> Result<()> {
        let reason = match result {
            Err(Error::AccountDeleted) => AuthRequiredReason::AccountDeleted,
            Err(Error::AccountBanned) => AuthRequiredReason::AccountBanned,
            Err(Error::SignedOut) if self.deletion_confirmed().await => {
                AuthRequiredReason::AccountDeleted
            }
            Err(Error::SignedOut) => AuthRequiredReason::Expired,
            result => return result,
        };
        tracing::warn!(?reason, "the sign-in ended");
        if matches!(reason, AuthRequiredReason::AccountDeleted) {
            self.forget_deleted_account().await?;
        } else {
            self.logout().await?;
        }
        self.emit_now(signed_out(reason));
        Ok(())
    }
}

/// What the saved sign-in waits for after this failure, unless it is over.
const fn waits_for(error: &Error) -> Option<AuthRestoringReason> {
    Some(match error {
        Error::UpdateRequired => AuthRestoringReason::UpdateRequired,
        Error::Dns | Error::Unreachable | Error::Timeout | Error::Dropped => {
            AuthRestoringReason::Offline
        }
        Error::SignedOut
        | Error::AccountDeleted
        | Error::AccountBanned
        | Error::Stale
        | Error::Closed => return None,
        _ => AuthRestoringReason::Unavailable,
    })
}

pub(super) const fn signed_out(reason: AuthRequiredReason) -> EventBody {
    EventBody::AuthRequired { reason }
}

pub(super) fn sign_in_cancelled() -> crate::text::Text {
    text!("The sign-in was cancelled.")
}

fn took_too_long() -> Error {
    Error::Text(text!("The sign-in took too long. Try again."))
}
