//! A sign-in with a code that the person types on another device.

use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;
use zeroize::{Zeroize as _, Zeroizing};

use super::{Oidc, Tokens, challenge, random_text, tokens};
use crate::{
    error::network::{Error, Result, invalid},
    web::validate_url,
};

#[derive(Deserialize)]
pub(crate) struct DeviceLogin {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: Option<u64>,
    #[serde(skip)]
    token_endpoint: String,
    #[serde(skip)]
    verifier: Zeroizing<String>,
}

impl DeviceLogin {
    pub(crate) fn code_page(&self) -> String {
        format!("{}#{}", self.verification_uri, self.user_code)
    }
}

impl Drop for DeviceLogin {
    fn drop(&mut self) {
        self.device_code.zeroize();
    }
}

impl Oidc {
    pub(crate) async fn start(&self) -> Result<DeviceLogin> {
        let discovery = self.discover().await?;
        let verifier = random_text()?;
        let challenge = challenge(&verifier);
        let form = [
            ("client_id", self.client_id.as_str()),
            ("scope", self.scope.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ];
        let (failure, answer) = self
            .post(&discovery.device_authorization_endpoint, &form)
            .await?;
        if let Some(failure) = failure {
            self.clear_discovery();
            return Err(failure.into());
        }
        let mut login: DeviceLogin = serde_json::from_slice(&answer)?;
        let page = Url::parse(&login.verification_uri)
            .map_err(|_| invalid("Invalid verification URL."))?;
        validate_url(&page)?;
        if page.fragment().is_some()
            || login.user_code.is_empty()
            || login.user_code.len() > 32
            || !login
                .user_code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid("Sign-in challenge is invalid."));
        }
        if login.expires_in == 0 || login.expires_in > 3600 || login.device_code.len() > 4096 {
            return Err(invalid("Sign-in challenge is invalid."));
        }
        login.token_endpoint = discovery.token_endpoint;
        login.verifier = verifier;
        Ok(login)
    }

    pub(crate) async fn poll(&self, login: DeviceLogin) -> Result<Tokens> {
        // Expiration covers the request and its response body as well as the poll interval.
        tokio::time::timeout(
            Duration::from_secs(login.expires_in),
            self.poll_device(login),
        )
        .await
        .map_err(|_| Error::Text(text!("The sign-in code expired.")))?
    }

    async fn poll_device(&self, login: DeviceLogin) -> Result<Tokens> {
        let form = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("device_code", login.device_code.as_str()),
            ("client_id", self.client_id.as_str()),
            ("code_verifier", login.verifier.as_str()),
        ];
        let mut interval = login.interval.unwrap_or(5).clamp(1, 60);
        loop {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            let (failure, answer) = self.post(&login.token_endpoint, &form).await?;
            if failure.is_none() {
                return tokens(&answer, None);
            }
            let error = serde_json::from_slice::<serde_json::Value>(&answer)?;
            match error.get("error").and_then(serde_json::Value::as_str) {
                Some("authorization_pending") => {}
                Some("slow_down") => interval = (interval + 5).min(60),
                Some("access_denied") => {
                    return Err(Error::Text(text!("The sign-in was declined.")));
                }
                Some("expired_token") => {
                    return Err(Error::Text(text!("The sign-in code expired.")));
                }
                _ => {
                    return Err(Error::Text(text!(
                        "The sign-in server could not complete this request."
                    )));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_page_carries_the_code_after_the_hash_only() {
        let login: DeviceLogin = serde_json::from_str(
            r#"{"device_code":"d","user_code":"WDJB-MJHT","verification_uri":"https://auth.example/realms/kodosi/device","verification_uri_complete":"https://auth.example/realms/kodosi/device?user_code=WDJB-MJHT","expires_in":900}"#,
        )
        .unwrap();
        assert_eq!(
            login.code_page(),
            "https://auth.example/realms/kodosi/device#WDJB-MJHT"
        );
    }
}
