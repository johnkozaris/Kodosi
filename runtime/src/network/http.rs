//! Requests to Kodosi's server, each with the proof of the person and the device that ask.

use std::{sync::Arc, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use futures_util::future::BoxFuture;
use reqwest::{Client, Method, RequestBuilder, Url};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{Error, Identity, Result, backend_client::Account, crypto, invalid};
use crate::identity::{
    keys::DeviceKeys,
    oidc::{read_bounded, validate_url},
};
use crate::text::Text;

pub(crate) struct Http {
    pub(crate) client: Client,
    pub(crate) websocket_tls: Arc<rustls::ClientConfig>,
    base: Url,
    compatibility: Mutex<Option<tokio::time::Instant>>,
    device_session: Mutex<Option<DeviceSession>>,
}

struct DeviceSession {
    user_id: String,
    device_id: String,
    token: Zeroizing<String>,
}

/// The account and the device that work goes on for, as they were when it began.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) http: Arc<Http>,
    pub(crate) account: Arc<Account>,
    pub(crate) user_id: String,
    pub(crate) display_name: String,
    pub(crate) keys: Arc<DeviceKeys>,
    pub(crate) enrolled: bool,
    pub(crate) notice: Option<Text>,
}

/// Who asks the server.
#[derive(Clone, Copy)]
pub(crate) struct Asker<'a> {
    credentials: &'a Credentials,
    role: Role,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Person,
    Device,
    Leaving,
}

impl Http {
    pub(crate) fn new(mut base: Url) -> Result<Self> {
        validate_url(&base)?;
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let websocket_tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .and_then(rustls_platform_verifier::BuilderVerifierExt::with_platform_verifier)
        .map_err(|_| invalid("Kodosi could not load the system certificate verifier."))?
        .with_no_client_auth();
        Ok(Self {
            client,
            websocket_tls: Arc::new(websocket_tls),
            base,
            compatibility: Mutex::new(None),
            device_session: Mutex::new(None),
        })
    }

    pub(crate) fn url(&self, path: &str) -> Result<Url> {
        if path.starts_with('/') || path.contains("..") {
            return Err(invalid("Backend path escaped its configured root."));
        }
        let url = self
            .base
            .join(path)
            .map_err(|_| invalid("Invalid backend path."))?;
        if url.origin() != self.base.origin() || !url.path().starts_with(self.base.path()) {
            return Err(invalid("Backend path escaped its configured root."));
        }
        Ok(url)
    }

    pub(crate) fn websocket_url(&self, path: &str) -> Result<Url> {
        let mut url = self.url(path)?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|()| invalid("Invalid connection service URL."))?;
        Ok(url)
    }

    pub(crate) async fn compatible(&self) -> Result<()> {
        let mut checked = self.compatibility.lock().await;
        if checked.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
            return Ok(());
        }
        let response = self
            .client
            .get(self.url("health/live")?)
            .timeout(Duration::from_secs(5))
            .send()
            .await?;
        let value: Value = parse(&read(response).await?)?;
        *checked = None;
        let reported = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("The server did not report its Kodosi versions."))
        };
        supported(
            crate::protocol::BACKEND_API_VERSION,
            reported("oldestApiContractVersion")?,
            reported("apiContractVersion")?,
        )?;
        let auth = reported("authContractVersion")?;
        supported(crate::protocol::AUTH_VERSION, auth, auth)?;
        supported(
            crate::protocol::TERMINAL_CONNECTION_VERSION,
            reported("oldestTerminalConnectionProtocolVersion")?,
            reported("terminalConnectionProtocolVersion")?,
        )?;
        *checked = Some(tokio::time::Instant::now());
        drop(checked);
        Ok(())
    }

    fn request(&self, method: Method, path: &str, body: &Value) -> Result<RequestBuilder> {
        let request = self.client.request(method, self.url(path)?);
        Ok(if body.is_null() {
            request
        } else {
            request.json(body)
        })
    }

    /// What someone asks who has this token, before Kodosi knows who they are.
    pub(crate) async fn bearer<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Value,
    ) -> Result<T> {
        self.compatible().await?;
        let request = self.request(method, path, &body)?.bearer_auth(token);
        parse(&read(request.send().await?).await?)
    }
}

impl Credentials {
    /// This approved device. Its requests carry its own session and end with the sign-in.
    pub(crate) const fn device(&self) -> Asker<'_> {
        self.asks_as(Role::Device)
    }

    /// The person, also before this device is approved.
    pub(crate) const fn person(&self) -> Asker<'_> {
        self.asks_as(Role::Person)
    }

    /// This device, which takes back what it gave the server after its person signed out.
    pub(crate) const fn leaving(&self) -> Asker<'_> {
        self.asks_as(Role::Leaving)
    }

    const fn asks_as(&self, role: Role) -> Asker<'_> {
        Asker {
            credentials: self,
            role,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        self.account.check()
    }

    pub(crate) fn identity(&self) -> Identity {
        Identity {
            user_id: self.user_id.clone(),
            device_id: self.keys.device_id.clone(),
            display_name: self.display_name.clone(),
            enrolled: self.enrolled,
        }
    }

    pub(crate) async fn device_session(&self) -> Result<Zeroizing<String>> {
        let mut held = self.http.device_session.lock().await;
        if let Some(session) = held.as_ref().filter(|session| {
            session.user_id == self.user_id && session.device_id == self.keys.device_id
        }) {
            return Ok(session.token.clone());
        }
        let ask = |path: &'static str, body: Value| {
            self.account.pass.show(move |token| {
                let body = body.clone();
                async move {
                    self.http
                        .bearer::<Value>(Method::POST, path, &token, body)
                        .await
                }
            })
        };
        let challenge = ask("api/me/devices/challenge", Value::Null).await?;
        let challenge_id = challenge
            .get("challengeId")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| invalid("Backend device challenge is invalid."))?;
        let challenge_bytes = challenge
            .get("challengeBytes")
            .and_then(Value::as_str)
            .and_then(|bytes| BASE64.decode(bytes).ok())
            .ok_or_else(|| invalid("Backend device challenge is absent."))?;
        let preimage = crypto::device_session_proof_preimage(
            &self.user_id,
            &self.keys.device_id,
            &challenge_id,
            &challenge_bytes,
        )?;
        let signature = crypto::sign(self.keys.signing_key(), &preimage)?;
        let proof = json!({
            "deviceId": self.keys.device_id,
            "challengeId": challenge_id,
            "signature": BASE64.encode(signature),
        });
        let opened = ask("api/me/device-sessions", proof).await?;
        let token = Zeroizing::new(
            opened
                .get("session")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("Backend device session is absent."))?
                .to_owned(),
        );
        *held = Some(DeviceSession {
            user_id: self.user_id.clone(),
            device_id: self.keys.device_id.clone(),
            token: token.clone(),
        });
        drop(held);
        Ok(token)
    }

    /// Sends it from this device. A session that the server no longer knows opens again once.
    async fn send_from_here(&self, request: RequestBuilder) -> Result<reqwest::Response> {
        let in_session = |request: RequestBuilder, session: &str| {
            request
                .header("X-Kodosi-Device-Id", &self.keys.device_id)
                .header("X-Kodosi-Device-Session", session)
                .send()
        };
        let session = self.device_session().await?;
        let response = in_session(again(&request)?, &session).await?;
        if response.status() != reqwest::StatusCode::PRECONDITION_REQUIRED {
            return Ok(response);
        }
        self.forget_device_session(&session).await;
        let session = self.device_session().await?;
        Ok(in_session(request, &session).await?)
    }

    pub(crate) async fn forget_device_session(&self, token: &str) {
        let mut held = self.http.device_session.lock().await;
        held.take_if(|session| session.token.as_str() == token);
    }
}

impl<'a> Asker<'a> {
    pub(crate) async fn get<T: DeserializeOwned>(self, path: &str) -> Result<T> {
        self.ask(Method::GET, path, Value::Null).await
    }

    /// `Value::Null` sends no body.
    pub(crate) async fn ask<T: DeserializeOwned>(
        self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<T> {
        let request = self.credentials.http.request(method, path, &body)?;
        let answer = self.answer(request).await?;
        let (body, _) = answer.ok_or_else(|| invalid("The server sent no answer."))?;
        parse(&body)
    }

    pub(crate) async fn tell(self, method: Method, path: &str, body: Value) -> Result<()> {
        let IgnoredAny = self.ask(method, path, body).await?;
        Ok(())
    }

    /// The answer with its tag, or nothing when the server still has the one that is known.
    pub(crate) async fn changed<T: DeserializeOwned>(
        self,
        path: &str,
        known: Option<&str>,
    ) -> Result<Option<(T, String)>> {
        let http = &self.credentials.http;
        let mut request = http.request(Method::GET, path, &Value::Null)?;
        if let Some(known) = known {
            request = request.header(reqwest::header::IF_NONE_MATCH, known);
        }
        let answer = self.answer(request).await?;
        answer
            .map(|(body, tag)| Ok((parse(&body)?, tag)))
            .transpose()
    }

    /// The body of the answer and its tag, or nothing when it did not change.
    fn answer(self, request: RequestBuilder) -> BoxFuture<'a, Result<Option<(Vec<u8>, String)>>> {
        Box::pin(async move {
            let credentials = self.credentials;
            let answering = async {
                if self.role != Role::Person && !credentials.enrolled {
                    return Err(Error::EnrollmentRequired);
                }
                credentials.http.compatible().await?;
                let pass = &credentials.account.pass;
                pass.show(|token| self.send(again(&request), token)).await
            };
            if self.role != Role::Device {
                return answering.await;
            }
            let lifetime = &credentials.account.lifetime;
            lifetime
                .run_until_cancelled(answering)
                .await
                .ok_or(Error::Stale)?
        })
    }

    async fn send(
        self,
        request: Result<RequestBuilder>,
        token: Zeroizing<String>,
    ) -> Result<Option<(Vec<u8>, String)>> {
        let request = request?.bearer_auth(token.as_str());
        let response = if self.role == Role::Person {
            request.send().await?
        } else {
            self.credentials.send_from_here(request).await?
        };
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        let tag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|tag| tag.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        Ok(Some((read(response).await?, tag)))
    }
}

/// The same request, to send it once more.
fn again(request: &RequestBuilder) -> Result<RequestBuilder> {
    let same = request.try_clone();
    same.ok_or_else(|| invalid("This request cannot be sent twice."))
}

async fn read(response: reqwest::Response) -> Result<Vec<u8>> {
    let status = response.status();
    let bytes = read_bounded(
        response,
        if status.is_success() {
            16 * 1024 * 1024
        } else {
            16 * 1024
        },
    )
    .await?;
    if let Some(refusal) = refusal(status.as_u16()) {
        return Err(refusal);
    }
    if !status.is_success() {
        let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        return Err(Error::Backend {
            status: status.as_u16(),
            message: backend_message(status.as_u16(), &body),
            limit: body.get("limit").and_then(Value::as_str).map(str::to_owned),
        });
    }
    Ok(bytes)
}

/// What the status alone says about the sign-in that asks.
pub(crate) fn refusal(status: u16) -> Option<Error> {
    match status {
        401 => Some(Error::Backend {
            status,
            message: super::Over::Ended.text(),
            limit: None,
        }),
        410 => Some(Error::AccountDeleted),
        423 => Some(Error::AccountBanned),
        _ => None,
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let body = if body.is_empty() { b"null" } else { body };
    Ok(serde_json::from_slice(body)?)
}

pub(crate) fn supported(own: u32, oldest: u64, current: u64) -> Result<()> {
    (u64::from(own) >= oldest).ok_or(Error::UpdateRequired)?;
    (u64::from(own) <= current).ok_or(Error::ServerOutdated)
}

fn backend_message(status: u16, body: &Value) -> Text {
    let known = || {
        body.get("error")
            .and_then(Value::as_str)
            .and_then(known_refusal)
    };
    match status {
        404 => known().unwrap_or_else(|| text!("That no longer exists on the Kodosi server.")),
        429 => known().unwrap_or_else(|| text!("Too many requests. Wait a minute and try again.")),
        500..=599 => text!("The Kodosi server had a problem. Try again in a moment."),
        _ => backend_text(body)
            .unwrap_or_else(|| text!("The Kodosi server could not complete the request.")),
    }
}

pub(crate) fn backend_text(body: &Value) -> Option<Text> {
    if let (Some(limit), Some(most)) = (
        body.get("limit").and_then(Value::as_str),
        body.get("most").and_then(Value::as_u64),
    ) && let Some(text) = plan_limit(limit, most)
    {
        return Some(text);
    }
    let words: String = body.get("error")?.as_str()?.chars().take(512).collect();
    if words.is_empty() {
        return None;
    }
    Some(known_refusal(&words).unwrap_or_else(|| Text::plain(words)))
}

fn known_refusal(words: &str) -> Option<Text> {
    backend_refusals()
        .into_iter()
        .find(|text| text.words() == words)
}

fn plan_limit(limit: &str, most: u64) -> Option<Text> {
    Some(match limit {
        "projects" => text!(
            "You own the most projects that you can own ({most}). Delete a project to make a new one.",
            most = most
        ),
        "projectPeople" => text!(
            "This project has the most people that it can have ({most}), with its open invitations.",
            most = most
        ),
        "sharePeople" => text!(
            "You chose more people than a session can have ({most}).",
            most = most
        ),
        "friends" => text!(
            "You have the most friends that you can have ({most}). Remove a friend first.",
            most = most
        ),
        "friendRequests" => text!(
            "You have the most open friend requests that you can have ({most}). Wait for an answer, or cancel a request.",
            most = most
        ),
        "devices" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again.",
            most = most
        ),
        "devicesRecovering" => text!(
            "This account has the most devices that it can have ({most}). Remove a device in Settings on one of your devices, then try again. If you have no other device, start fresh on this device.",
            most = most
        ),
        _ => return None,
    })
}

fn backend_refusals() -> Vec<Text> {
    vec![
        text!("An existing trusted device must approve this device."),
        text!("Another Kodosi account has this user name."),
        text!("Approve this device before you use shared sessions."),
        text!("Choose another person."),
        text!("Delete your account on the account page of the sign-in service."),
        text!("Invalid device code."),
        text!("Invite an accepted friend."),
        text!("Leave a project before you join or make another."),
        text!("Leave the project to leave its shared sessions."),
        text!("No Kodosi account has this user name."),
        text!("Only the computer that hosts a session can add it."),
        text!("Only the computer that hosts this session can change it."),
        text!("Only the owner can change this session."),
        text!("Refresh the project before changing its members."),
        text!("Remove the current recovery key first."),
        text!("Project keys changed; refresh before posting."),
        text!("Project keys changed; refresh before retrying."),
        text!("Project membership changed; refresh before retrying."),
        text!("Share a session only with accepted friends."),
        text!("Sign in again to delete your account."),
        text!("Sign in again to start fresh on this device."),
        text!("That computer is busy. Try again in a moment."),
        text!("That computer is not online."),
        text!("The Kodosi server is busy. Open the session again in a moment."),
        text!("The approval has already changed."),
        text!("The connection is too slow."),
        text!("The current state changed; refresh before retrying."),
        text!("The device challenge expired or was already used."),
        text!("The device connection closed."),
        text!("The friend list changed on another device."),
        text!("The project devices changed. Refresh before retrying."),
        text!("The project signing device changed."),
        text!("A project member's identity changed."),
        text!("The list of devices changed. Refresh before retrying."),
        text!("The device proof is expired or dated in the future."),
        text!("The session's computer is offline."),
        text!("The owner cannot leave the project. Delete it instead."),
        text!("The requested change conflicts with current state."),
        text!("The project has reached its item limit."),
        text!("This session's project changed; refresh before retrying."),
        text!("The server could not check this session; try again."),
        text!("The server has reached its limit of session connections."),
        text!("The sharing of this session changed; refresh before retrying."),
        text!("The sign-in service gave no user name that Kodosi can use."),
        text!("There are too many sessions to list."),
        text!("This Kodosi account was deleted."),
        text!("This account has no recovery key."),
        text!("This device was removed."),
        text!("This invitation is no longer available."),
        text!("This operation is not authorized."),
        text!("This person does not take friend requests from you."),
        text!("This person has the most friends that they can have."),
        text!("This person has too many open friend requests. Try again later."),
        text!("This person has too many open project invitations."),
        text!(
            "This project is full, because its tasks and repositories use all of its space. Make a new project to continue."
        ),
        text!("This project item changed; refresh before retrying."),
        text!("This session is no longer available."),
        text!("This session is not shared with you."),
        text!(
            "This session is shared with its project. Remove it from the project to share it with friends."
        ),
        text!("This session was replaced."),
        text!("Too many connected participants."),
        text!("Too many device connections."),
        text!(
            "Too many of your sessions wait to close on offline computers. Remove the computers that do not come back."
        ),
        text!("Too many open views."),
        text!("Too many pending device approvals."),
        text!("Unblock this person first."),
        text!("You can delete only your own messages."),
        text!("You cannot leave your own session."),
        text!("You have too many sessions."),
        text!("You tried too many user names. You can try another one in 30 minutes."),
    ]
}

#[cfg(test)]
pub(crate) fn current_versions() -> Value {
    serde_json::json!({
        "apiContractVersion": crate::protocol::BACKEND_API_VERSION,
        "oldestApiContractVersion": crate::protocol::BACKEND_API_VERSION,
        "authContractVersion": crate::protocol::AUTH_VERSION,
        "terminalConnectionProtocolVersion": crate::protocol::TERMINAL_CONNECTION_VERSION,
        "oldestTerminalConnectionProtocolVersion": crate::protocol::TERMINAL_CONNECTION_VERSION,
    })
}
