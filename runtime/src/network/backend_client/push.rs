//! Where the server sends push notices for this phone.

use std::time::Duration;

use reqwest::Method;
use serde_json::Value;

use super::{BackendClient, Error, Result};

const PUSH_TOKEN: &str = "api/me/push-token";
const SIGN_OUT_WAIT: Duration = Duration::from_secs(3);

impl BackendClient {
    pub(super) async fn register_push(&self, token: Value) -> Result<()> {
        let credentials = self.credentials()?;
        let device = credentials.device();
        available(device.tell(Method::PUT, PUSH_TOKEN, token).await)
    }

    pub(super) async fn unregister_push(&self) -> Result<()> {
        match self.credentials() {
            Ok(credentials) if credentials.enrolled => {
                let device = credentials.device();
                available(device.tell(Method::DELETE, PUSH_TOKEN, Value::Null).await)
            }
            Ok(_) | Err(Error::SignedOut) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn unregister_push_before_sign_out(&self) {
        let Some(credentials) = self.person().filter(|person| person.enrolled) else {
            return;
        };
        let removal = credentials
            .leaving()
            .tell(Method::DELETE, PUSH_TOKEN, Value::Null);
        match tokio::time::timeout(SIGN_OUT_WAIT, removal).await {
            Ok(removed) => {
                if let Err(error) = available(removed) {
                    tracing::warn!(%error, "the push token of this device stays on the server after the sign-out");
                }
            }
            Err(_) => {
                tracing::warn!(
                    "the push token of this device stays on the server, because it took too long"
                );
            }
        }
    }
}

fn available(result: Result<()>) -> Result<()> {
    match result {
        Err(Error::Backend { status: 404, .. }) => Ok(()),
        result => result,
    }
}
