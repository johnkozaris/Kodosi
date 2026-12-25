//! What lets a signed-in person in at the server. A pass holds for some minutes. It is renewed
//! before it ends, and when the server refuses it. The tokens behind it are nowhere else.

use std::sync::{Arc, MutexGuard, PoisonError};

use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{
    identity::{
        oidc::{Oidc, Tokens},
        storage::Secrets,
    },
    network::{Error, Result},
    text::Text,
};

/// Why a sign-in is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Over {
    /// The sign-in service does not renew it any more.
    Ended,
    Deleted,
    Banned,
}

impl Over {
    /// The one that an error tells of, if it does.
    pub(super) const fn of(error: &Error) -> Option<Self> {
        match error {
            Error::SignedOut => Some(Self::Ended),
            Error::AccountDeleted => Some(Self::Deleted),
            Error::AccountBanned => Some(Self::Banned),
            _ => None,
        }
    }

    /// Why the person is signed out.
    pub(crate) fn text(self) -> Text {
        match self {
            Self::Ended => text!("Your sign-in has ended. Sign in again."),
            Self::Deleted => Error::AccountDeleted.text(),
            Self::Banned => Error::AccountBanned.text(),
        }
    }
}

/// Where passes are renewed, and their tokens saved for the next start.
#[derive(Clone)]
pub(super) struct Office {
    pub(super) oidc: Arc<Oidc>,
    pub(super) secrets: Secrets,
    /// Calls the part that keeps the sign-in.
    pub(super) look: Arc<Notify>,
}

pub(crate) struct Pass {
    office: Office,
    /// Ends with the sign-in.
    lifetime: CancellationToken,
    state: std::sync::Mutex<State>,
    /// Whoever renews the tokens holds it until they are saved.
    renewing: Mutex<()>,
}

/// Held for a moment only.
#[derive(Default)]
struct State {
    tokens: Option<Tokens>,
    unsaved: bool,
    /// The log says that they could not be saved.
    save_failed: bool,
    /// The server knows the open connection by the pass before.
    untold: bool,
    over: Option<Over>,
}

impl Pass {
    pub(super) fn new(office: Office, lifetime: CancellationToken) -> Self {
        Self {
            office,
            lifetime,
            state: std::sync::Mutex::default(),
            renewing: Mutex::default(),
        }
    }

    pub(super) const fn office(&self) -> &Office {
        &self.office
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn check(&self) -> Result<()> {
        (!self.lifetime.is_cancelled()).ok_or(Error::Stale)
    }

    /// Takes the tokens of a sign-in. New ones still have to be saved.
    pub(super) fn take(&self, tokens: Tokens, saved: bool) {
        let mut state = self.state();
        state.tokens = Some(tokens);
        state.unsaved = !saved;
    }

    pub(super) fn has_tokens(&self) -> bool {
        self.state().tokens.is_some()
    }

    fn tokens(&self) -> Result<Tokens> {
        self.state().tokens.clone().ok_or(Error::SignedOut)
    }

    /// Asks the server with the pass, and once more with a new one when the server refuses it.
    pub(crate) async fn show<T, F>(&self, ask: impl Fn(Zeroizing<String>) -> F) -> Result<T>
    where
        F: Future<Output = Result<T>>,
    {
        let held = self.tokens()?;
        if held.ends_soon()
            && let Err(error) = self.renew(None).await
            && held.ended()
        {
            return Err(error);
        }
        let shown = self.token()?;
        let mut answer = ask(shown.clone()).await;
        if answer.as_ref().is_err_and(Error::refuses_token) {
            self.renew(Some(&shown)).await?;
            answer = ask(self.token()?).await;
        }
        answer.inspect_err(|error| self.heard(error))
    }

    fn token(&self) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(self.tokens()?.access_token.clone()))
    }

    /// Renews the pass when it ends soon, or when the server `refused` this one. Others who need a
    /// new one wait for the same renewal.
    pub(super) async fn renew(&self, refused: Option<&str>) -> Result<()> {
        let _renewing = self.renewing.lock().await;
        self.check()?;
        let tokens = self.tokens()?;
        if tokens.ends_soon() || refused == Some(&tokens.access_token) {
            let renewed = self.office.oidc.refresh(&tokens).await;
            let renewed = renewed.inspect_err(|error| self.heard(error))?;
            self.check()?;
            {
                let mut state = self.state();
                state.tokens = Some(renewed);
                (state.unsaved, state.untold) = (true, true);
            }
            self.office.look.notify_one();
        }
        match self.save().await {
            Err(error) if error.user_facing() => {
                if !std::mem::replace(&mut self.state().save_failed, true) {
                    tracing::warn!(%error, "the renewed sign-in was not saved; it is used and saved later");
                }
                Ok(())
            }
            saved => saved,
        }
    }

    /// Saves the tokens of a new sign-in.
    pub(super) async fn keep(&self) -> Result<()> {
        let _renewing = self.renewing.lock().await;
        self.save().await
    }

    async fn save(&self) -> Result<()> {
        if !self.state().unsaved {
            return Ok(());
        }
        let text = Zeroizing::new(serde_json::to_string(&self.tokens()?)?);
        let saving = self
            .office
            .secrets
            .run(self.lifetime.clone(), move |store| {
                store.store("tokens", &text)
            });
        saving.await?;
        self.check()?;
        let mut state = self.state();
        (state.unsaved, state.save_failed) = (false, false);
        Ok(())
    }

    /// Whether the server has to hear of a renewal. It says so once for each.
    pub(super) fn take_untold(&self) -> bool {
        std::mem::take(&mut self.state().untold)
    }

    pub(super) fn still_untold(&self) {
        self.state().untold = true;
    }

    pub(crate) fn over(&self) -> Option<Over> {
        self.state().over
    }

    /// Whoever hears that the sign-in is over says it here. The part that keeps the sign-in ends it.
    pub(super) fn heard(&self, error: &Error) {
        if let Some(over) = Over::of(error) {
            self.end(over);
        }
    }

    pub(super) fn end(&self, over: Over) {
        {
            let mut state = self.state();
            // The deletion of an account also ends its sign-in.
            if state.over != Some(Over::Deleted) {
                state.over = Some(over);
            }
        }
        self.office.look.notify_one();
    }
}

#[cfg(test)]
mod tests;
