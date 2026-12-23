//! Deleting the account, on the page of the sign-in service when it has one.

use super::{sign_in::signed_out, *};
use crate::protocol::AuthRequiredReason;

#[cfg(not(test))]
const DELETION_POLL: Duration = Duration::from_secs(3);
#[cfg(test)]
const DELETION_POLL: Duration = Duration::from_millis(50);
pub(crate) const DELETION_LIFE: Duration = Duration::from_mins(15);

impl BackendClient {
    pub(super) async fn delete_account(&self, request: &str) -> Result<Done> {
        let credentials = self.credentials()?;
        let profile: Value = credentials.person().get("api/me").await?;
        let Some(page) = profile.get("deletionUri").and_then(Value::as_str) else {
            credentials
                .person()
                .tell(Method::DELETE, "api/me", Value::Null)
                .await?;
            self.forget_deleted_account().await?;
            return Ok(signed_out(AuthRequiredReason::AccountDeleted).into());
        };
        let page = self.deletion_page(page)?;
        self.watch_deletion(credentials, request.to_owned());
        Ok(Done::later(EventBody::AuthDeletionPending {
            request_id: request.to_owned(),
            confirmation_uri: page,
        }))
    }

    fn deletion_page(&self, page: &str) -> Result<String> {
        let issuer = self.inner.config.issuer.trim_end_matches('/');
        if page.len() > 4096
            || page.chars().any(char::is_control)
            || !page.starts_with(&format!("{issuer}/protocol/openid-connect/auth?"))
        {
            return Err(invalid(
                "The server named an account deletion page outside the sign-in service.",
            ));
        }
        Ok(page.to_owned())
    }

    fn watch_deletion(&self, credentials: Credentials, request: String) {
        let started = tokio::time::Instant::now();
        credentials.account.state().deletion = Some(started);
        let this = self.clone();
        tokio::spawn(async move {
            let account = &credentials.account;
            let outcome = loop {
                let waiting = tokio::time::sleep(DELETION_POLL);
                if account
                    .lifetime
                    .run_until_cancelled(waiting)
                    .await
                    .is_none()
                {
                    break Err(text!(
                        "The account changed before you confirmed the deletion."
                    ));
                }
                let _operation = this.inner.operations.write().await;
                if account.state().deletion != Some(started) {
                    break Err(text!("The account deletion was cancelled."));
                }
                if started.elapsed() >= DELETION_LIFE {
                    account.state().deletion = None;
                    break Err(text!("Kodosi stopped waiting for the confirmation."));
                }
                match this.deleted().await {
                    Ok(true) => break Ok(()),
                    Ok(false) => {}
                    Err(error) if error.user_facing() => {
                        tracing::warn!(%error, "the account deletion was not read; it will be tried again");
                    }
                    Err(_) => break Err(text!("Kodosi could not confirm the account deletion.")),
                }
            };
            if this.inner.shutdown.is_cancelled() {
                return;
            }
            let operation = "auth.deleteAccount";
            let answer = match outcome {
                Ok(()) => EventBody::done(&request, operation),
                Err(message) => EventBody::failed(&request, operation, message, None),
            };
            this.emit_now(answer);
        });
    }

    /// Whether the account is gone. Then this device signs out.
    async fn deleted(&self) -> Result<bool> {
        match self.credentials()?.person().get::<Value>("api/me").await {
            Ok(_) => Ok(false),
            Err(Error::AccountDeleted) => {
                self.sign_in_kept(Err(Error::AccountDeleted)).await?;
                Ok(true)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) async fn deletion_confirmed(&self) -> bool {
        let Ok(credentials) = self.credentials() else {
            return false;
        };
        if credentials.account.state().deletion.is_none() {
            return false;
        }
        matches!(
            credentials.person().get::<Value>("api/me").await,
            Err(Error::AccountDeleted)
        )
    }
}
