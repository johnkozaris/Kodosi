//! Signing in with the system browser, the app's own page or a code.

use super::*;

impl BackendClient {
    pub(super) async fn complete_login(
        &self,
        tokens: impl Future<Output = Result<Tokens>>,
        cancel: CancellationToken,
        generation: u64,
        request: String,
    ) {
        // The challenge belongs to the account lifetime created when discovery succeeded.
        let account = self.inner.state.lock().await.account_cancel.clone();
        let complete = async {
            terminal_connections::check_generation(self, generation)?;
            let tokens = tokens.await?;
            terminal_connections::check_generation(self, generation)?;
            self.may_sign_in(&tokens, &request).await?;
            let _operation = self.inner.operations.write().await;
            terminal_connections::check_generation(self, generation)?;
            self.emit_for(generation, None, json!({"type":"auth.finalizing"}));
            self.finish_login(tokens, generation, &cancel).await
        };
        let result = tokio::select! {
            biased;
            () = self.inner.shutdown.cancelled() => return,
            () = cancel.cancelled() => Err(Error::Stale),
            () = account.cancelled() => Err(Error::Stale),
            result = complete => result,
        };
        let answer = match result {
            Ok(()) => {
                json!({"type":"auth.result","requestId":request,"operation":"auth.login.start"})
            }
            Err(Error::Closed) => return,
            Err(error) if error.user_facing() && !cancel.is_cancelled() => {
                let mut answer = json!({"type":"auth.error","requestId":request,"operation":"auth.login.start","message":error.text()});
                if matches!(error, Error::NotAllowed(_)) {
                    answer["cause"] = json!(crate::protocol::ErrorCause::Declined);
                }
                answer
            }
            Err(_) => {
                json!({"type":"auth.error","requestId":request,"operation":"auth.login.start","message":sign_in_cancelled()})
            }
        };
        self.emit_for(
            self.generation(),
            self.identity().map(|identity| identity.user_id),
            answer,
        );
    }

    pub(crate) fn hear_sign_ins(&self) -> mpsc::Receiver<SignIn> {
        let (sender, receiver) = mpsc::channel(1);
        *self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sender);
        receiver
    }

    async fn may_sign_in(&self, tokens: &Tokens, request: &str) -> Result<()> {
        let Some(sign_ins) = self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        else {
            return Ok(());
        };
        let profile: Value = self
            .inner
            .http
            .bearer(Method::GET, "api/me", &tokens.access_token, Value::Null)
            .await?;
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

    async fn challenge<T>(
        &self,
        cancel: &CancellationToken,
        prepare: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let challenge = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(Error::Stale),
            result = prepare => result?,
        };
        // Finish retiring the old account even if cancellation arrives during cleanup.
        self.logout().await?;
        if cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok(challenge)
    }

    pub(super) async fn start_login(
        &self,
        before: u64,
        args: &Value,
        request: String,
        cancel: CancellationToken,
    ) -> Result<Option<Value>> {
        if self.inner.restore_pending.load(Ordering::Acquire) {
            let restored = cancel
                .run_until_cancelled(self.restore_saved(before))
                .await
                .ok_or(Error::Stale)?;
            self.sign_in_kept(restored).await?;
            if self.identity().is_some() {
                return Ok(None);
            }
        }
        let oidc = self.oidc()?;
        let this = self.clone();
        let listener = match args.get("browser").and_then(Value::as_str) {
            None => {
                let login = self.challenge(&cancel, oidc.start()).await?;
                let generation = self.generation();
                let event = json!({"type":"auth.device_code","requestId":request,"userCode":login.user_code,"verificationUri":login.code_page()});
                tokio::spawn(async move {
                    this.complete_login(oidc.poll(login), cancel, generation, request)
                        .await;
                });
                return Ok(Some(event));
            }
            Some("system") => Some(Loopback::bind().await?),
            Some("app") => None,
            Some(_) => return Err(invalid("Unknown sign-in browser.")),
        };
        let redirect = listener
            .as_ref()
            .map_or(APP_REDIRECT, Loopback::redirect_uri);
        let language = sign_in_language(args);
        let login = self
            .challenge(&cancel, oidc.browser(redirect, language))
            .await?;
        let generation = self.generation();
        let event = json!({"type":"auth.browser","requestId":request,"url":login.page});
        if let Some(listener) = listener {
            tokio::spawn(async move {
                let tokens = async {
                    let (answer, stream) =
                        tokio::time::timeout(SIGN_IN_LIFE, listener.answer(&login))
                            .await
                            .map_err(|_| {
                                Error::Text(text!("The sign-in took too long. Try again."))
                            })??;
                    let tokens = oidc.redeem(&login, &answer).await;
                    let outcome = tokens.as_ref().map(|_| ()).map_err(Error::text);
                    loopback::finish(stream, outcome, language).await;
                    tokens
                };
                this.complete_login(tokens, cancel, generation, request)
                    .await;
            });
        } else {
            let mut signing_in = self.inner.signing_in.lock().map_err(|_| Error::Closed)?;
            if cancel.is_cancelled() {
                return Err(Error::Stale);
            }
            signing_in.page = Some(AppLogin {
                login,
                generation,
                until: tokio::time::Instant::now() + SIGN_IN_LIFE,
                request,
            });
        }
        Ok(Some(event))
    }

    pub(super) async fn sign_in_kept(&self, result: Result<()>) -> Result<()> {
        let reason = match result {
            Err(Error::AccountDeleted) => "accountDeleted",
            Err(Error::AccountBanned) => "accountBanned",
            Err(Error::SignedOut) if self.deletion_confirmed().await => "accountDeleted",
            Err(Error::SignedOut) => "expired",
            result => return result,
        };
        tracing::warn!(reason, "the sign-in ended");
        if reason == "accountDeleted" {
            self.forget_deleted_account().await?;
        } else {
            self.logout().await?;
        }
        self.emit_for(
            self.generation(),
            None,
            json!({"type":"auth.required","reason":reason}),
        );
        Ok(())
    }
}

pub(super) fn sign_in_cancelled() -> crate::text::Text {
    text!("The sign-in was cancelled.")
}

fn sign_in_language(args: &Value) -> crate::text::Language {
    args.get("language")
        .and_then(Value::as_str)
        .map_or_default(crate::text::Language::of)
}
