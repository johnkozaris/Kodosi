//! Signs a person in at the identity provider, in a browser or with a code, and renews the sign-in.

use std::{sync::Mutex, time::Duration};

use aws_lc_rs::digest::{SHA256, digest};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize as _, Zeroizing};

use crate::{
    error::network::{Error, Result, invalid},
    web::{read_bounded, validate_url},
};

mod browser;
mod device;

pub(crate) use browser::{APP_REDIRECT, BrowserLogin};

const MAX_REPLY: usize = 256 * 1024;
const DISCOVERY_LIFE: Duration = Duration::from_hours(1);

/// The sign-in service.
pub(crate) struct Oidc {
    client: Client,
    issuer: Url,
    client_id: String,
    scope: String,
    discovery: Mutex<Option<(tokio::time::Instant, Discovery)>>,
}

#[derive(Clone, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    device_authorization_endpoint: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: u64,
}

impl Tokens {
    /// Whether the access token ends so soon that a request with it can come too late.
    pub(crate) fn ends_soon(&self) -> bool {
        self.expires_at <= crate::clock::now_ms() + 60_000
    }

    pub(crate) fn ended(&self) -> bool {
        self.expires_at <= crate::clock::now_ms()
    }
}

impl Drop for Tokens {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(refresh) = self.refresh_token.as_mut() {
            refresh.zeroize();
        }
    }
}

#[derive(Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    token_type: String,
}

impl Drop for TokenReply {
    fn drop(&mut self) {
        self.access_token.zeroize();
        if let Some(refresh) = self.refresh_token.as_mut() {
            refresh.zeroize();
        }
    }
}

impl Oidc {
    pub(crate) fn new(
        client: Client,
        issuer: &str,
        client_id: String,
        scopes: &[String],
    ) -> Result<Self> {
        let issuer =
            Url::parse(issuer).map_err(|_| invalid("The sign-in issuer is not configured."))?;
        validate_url(&issuer)?;
        if issuer.query().is_some() {
            return Err(invalid("OIDC issuer must not contain a query."));
        }
        Ok(Self {
            client,
            issuer,
            client_id,
            scope: scopes.join(" "),
            discovery: Mutex::new(None),
        })
    }

    fn clear_discovery(&self) {
        if let Ok(mut kept) = self.discovery.lock() {
            *kept = None;
        }
    }

    async fn discover(&self) -> Result<Discovery> {
        if let Ok(kept) = self.discovery.lock()
            && let Some((at, discovery)) = kept.as_ref()
            && at.elapsed() < DISCOVERY_LIFE
        {
            return Ok(discovery.clone());
        }
        let endpoint = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.as_str().trim_end_matches('/')
        );
        let response = self.client.get(endpoint).send().await?.error_for_status()?;
        let bytes = read_bounded(response, MAX_REPLY).await?;
        let discovery: Discovery = serde_json::from_slice(&bytes)?;
        if discovery.issuer.trim_end_matches('/') != self.issuer.as_str().trim_end_matches('/') {
            return Err(invalid("The sign-in server returned a different issuer."));
        }
        for endpoint in [
            &discovery.authorization_endpoint,
            &discovery.token_endpoint,
            &discovery.device_authorization_endpoint,
        ] {
            let endpoint =
                Url::parse(endpoint).map_err(|_| invalid("Invalid sign-in endpoint."))?;
            validate_url(&endpoint)?;
            if endpoint.origin() != self.issuer.origin() {
                return Err(invalid(
                    "Sign-in endpoints must belong to the configured issuer.",
                ));
            }
        }
        if let Ok(mut kept) = self.discovery.lock() {
            *kept = Some((tokio::time::Instant::now(), discovery.clone()));
        }
        Ok(discovery)
    }

    /// The answer to a form, and the failure that its status names.
    async fn post(
        &self,
        endpoint: &str,
        form: &[(&str, &str)],
    ) -> Result<(Option<reqwest::Error>, Zeroizing<Vec<u8>>)> {
        let sent = self.client.post(endpoint).form(form).send().await;
        let response = sent.inspect_err(|_| self.clear_discovery())?;
        let failure = response.error_for_status_ref().err();
        let answer = read_bounded(response, MAX_REPLY).await?;
        Ok((failure, Zeroizing::new(answer)))
    }

    pub(crate) async fn refresh(&self, previous: &Tokens) -> Result<Tokens> {
        let refresh = previous.refresh_token.as_deref().ok_or(Error::SignedOut)?;
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", self.client_id.as_str()),
        ];
        let endpoint = self.discover().await?.token_endpoint;
        let (failure, answer) = self.post(&endpoint, &form).await?;
        let Some(failure) = failure else {
            return tokens(&answer, Some(refresh));
        };
        if grant_ended(&answer) {
            return Err(Error::SignedOut);
        }
        self.clear_discovery();
        Err(failure.into())
    }
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()))
}

fn random_text() -> Result<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0_u8; 32]);
    aws_lc_rs::rand::fill(bytes.as_mut()).map_err(|_| Error::Closed)?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_ref())))
}

fn grant_ended(reply: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(reply)
        .is_ok_and(|reply| reply["error"] == "invalid_grant")
}

fn tokens(bytes: &[u8], previous_refresh: Option<&str>) -> Result<Tokens> {
    let mut reply: TokenReply = serde_json::from_slice(bytes)?;
    if !reply.token_type.eq_ignore_ascii_case("bearer")
        || reply.access_token.is_empty()
        || reply.expires_in == 0
    {
        return Err(invalid(
            "The sign-in response did not contain a valid access token.",
        ));
    }
    Ok(Tokens {
        access_token: std::mem::take(&mut reply.access_token),
        refresh_token: reply
            .refresh_token
            .take()
            .or_else(|| previous_refresh.map(str::to_owned)),
        expires_at: crate::clock::now_ms().saturating_add(reply.expires_in.saturating_mul(1000)),
    })
}

#[cfg(test)]
mod tests;
