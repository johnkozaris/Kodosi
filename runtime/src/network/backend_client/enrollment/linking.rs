//! A new device that another one approves, with a code that is typed or scanned.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::tell_apart;
use crate::{
    EventBody,
    identity::{
        ML_DSA_65_PUBLIC_KEY_LEN,
        crypto::decode,
        link_code::{
            LinkIdentity, LinkKey, LinkSecret, NONCE_LEN, PROOF_LEN, ScannedLink, new_code,
            scanned_link, typed_code,
        },
        qr_code,
    },
    network::{
        AccountNews, Error, Result,
        backend_client::{
            BackendClient, account::Account, device_identity, host_label, path_segment,
        },
        http::Credentials,
        invalid, untrusted, wire,
    },
    protocol::DeviceLinkOutcome,
    text::Text,
};

const LINK_REQUESTS: usize = 5;
pub(crate) const LINK_LIFE: Duration = Duration::from_mins(10);
const LINK_POLL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(crate) struct PendingLink {
    pub(in super::super) device_code: String,
    pub(in super::super) request_id: String,
    pub(in super::super) key: Arc<LinkKey>,
    pub(in super::super) started: Instant,
    pub(in super::super) accepted: bool,
}

#[derive(Clone)]
pub(crate) struct PendingOffer {
    secret: Arc<LinkSecret>,
    started: tokio::time::Instant,
    refused: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct LinkRequest {
    pub(super) request_id: Uuid,
    pub(super) device_id: String,
    pub(super) device_label: String,
    signing_public_key: String,
    nonce: String,
    proof: String,
}

pub(in super::super) struct LinkedDevice {
    request_id: Uuid,
    pub(in super::super) device_id: String,
    label: String,
    signing_public_key: Vec<u8>,
    key: LinkKey,
}

pub(in super::super) fn request_with_secret<'a>(
    user_id: &str,
    requests: impl IntoIterator<Item = &'a LinkRequest>,
    secret: &LinkSecret,
) -> Result<Option<LinkedDevice>> {
    for request in requests.into_iter().take(LINK_REQUESTS) {
        let signing_public_key = decode(&request.signing_public_key, ML_DSA_65_PUBLIC_KEY_LEN)?;
        let key = LinkKey::derive(secret, &decode(&request.nonce, NONCE_LEN)?)?;
        let identity = LinkIdentity {
            user_id,
            device_id: &request.device_id,
            label: &request.device_label,
            signing_public_key: &signing_public_key,
        };
        if key.proves_request(&identity, &decode(&request.proof, PROOF_LEN)?)? {
            return Ok(Some(LinkedDevice {
                request_id: request.request_id,
                device_id: request.device_id.clone(),
                label: request.device_label.clone(),
                signing_public_key,
                key,
            }));
        }
    }
    Ok(None)
}

impl PendingOffer {
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.secret, &other.secret)
    }
}

impl Account {
    /// The offer with this secret, for as long as it stands.
    fn offer(&self, secret: &Arc<LinkSecret>) -> Option<PendingOffer> {
        let offer = self.state().offer.clone()?;
        Arc::ptr_eq(&offer.secret, secret).then_some(offer)
    }

    fn end_offer(&self, offer: &PendingOffer) {
        self.state().offer.take_if(|current| current.is(offer));
    }
}

pub(in super::super) const fn offer_resolved(
    outcome: DeviceLinkOutcome,
    device_label: Option<String>,
    message: Option<Text>,
) -> EventBody {
    EventBody::DeviceLinkOfferResolved {
        outcome,
        device_label,
        message,
    }
}

fn another_account() -> Error {
    Error::Text(text!(
        "This code is from another account. Sign in to the same account on both devices."
    ))
}

impl BackendClient {
    /// Asks another device to approve this one. A code that this device did not scan comes back.
    pub(in super::super) async fn start_link(
        &self,
        scanned: Option<&str>,
    ) -> Result<Option<(String, Vec<String>)>> {
        let credentials = self.reapproval_credentials().await?;
        if credentials.enrolled {
            return Err(Error::Text(text!("This device is already approved.")));
        }
        let secret = match scanned.map(scanned_link) {
            None => LinkSecret::Typed(new_code()?),
            Some(Some(ScannedLink {
                user_id,
                secret: secret @ LinkSecret::Scanned(_),
            })) => {
                if user_id != credentials.user_id {
                    return Err(another_account());
                }
                secret
            }
            Some(_) => {
                return Err(Error::Text(text!(
                    "Scan the code that Add a device shows on a device that you already use."
                )));
            }
        };
        let (shown, pace) = match &secret {
            LinkSecret::Typed(code) => {
                let qr = qr_code::rows(&secret.link(&credentials.user_id));
                (Some((code.clone(), qr)), LINK_POLL)
            }
            LinkSecret::Scanned(_) => (None, LINK_POLL / 2),
        };
        let label = host_label();
        let mut nonce = [0; NONCE_LEN];
        aws_lc_rs::rand::fill(&mut nonce).map_err(|_| Error::Closed)?;
        let (user, keys, name) = (
            credentials.user_id.clone(),
            Arc::clone(&credentials.keys),
            label.clone(),
        );
        let (key, proof) = tokio::task::spawn_blocking(move || {
            let key = LinkKey::derive(&secret, &nonce)?;
            let proof = key.request_proof(&LinkIdentity {
                user_id: &user,
                device_id: &keys.device_id,
                label: &name,
                signing_public_key: keys.signing_public(),
            })?;
            Ok::<_, Error>((key, proof))
        })
        .await
        .map_err(|_| Error::Closed)??;
        let request = json!({
            "deviceId":credentials.keys.device_id, "deviceLabel":label, "nonce":BASE64.encode(nonce),
            "signingPublicKey":BASE64.encode(credentials.keys.signing_public()), "proof":BASE64.encode(proof),
        });
        let link: Value = credentials
            .person()
            .ask(Method::POST, "api/devices/link/init", request)
            .await?;
        let device_code = wire::text(&link, "deviceCode")?.to_owned();
        credentials.account.state().link = Some(PendingLink {
            device_code: device_code.clone(),
            request_id: wire::text(&link, "requestId")?.to_owned(),
            key: Arc::new(key),
            started: Instant::now(),
            accepted: false,
        });
        let account = Arc::clone(&credentials.account);
        self.watch(&credentials.account, pace, move |network| {
            let link = account.state().link.clone();
            let link = link.filter(|link| link.device_code == device_code);
            async move { Some(network.poll_link(link?).await) }
        });
        Ok(shown)
    }

    /// Looks again and again, while no command runs, until there is nothing left to look for.
    fn watch<F>(&self, account: &Account, pace: Duration, look: impl Fn(Self) -> F + Send + 'static)
    where
        F: Future<Output = Option<Result<()>>> + Send,
    {
        let network = self.clone();
        let lifetime = account.lifetime.clone();
        tokio::spawn(async move {
            while lifetime
                .run_until_cancelled(tokio::time::sleep(pace))
                .await
                .is_some()
            {
                let _operation = network.inner.operations.write().await;
                match look(network.clone()).await {
                    None => break,
                    Some(Err(error)) if error.user_facing() => {
                        tracing::warn!(%error, "a device approval was not read; it will be tried again");
                    }
                    Some(_) => {}
                }
            }
        });
    }

    pub(super) async fn link_requests(
        &self,
        credentials: &Credentials,
    ) -> Result<Vec<LinkRequest>> {
        credentials.device().get("api/devices/link/requests").await
    }

    pub(in super::super) async fn cancel_link(&self) -> Result<()> {
        let credentials = self.credentials()?;
        let link = credentials.account.state().link.clone();
        if let Some(link) = link {
            let request = path_segment(&link.request_id)?;
            let path = format!("api/devices/link/requests/{request}");
            credentials
                .person()
                .tell(Method::DELETE, &path, Value::Null)
                .await?;
            credentials.account.state().link = None;
        }
        Ok(())
    }

    async fn poll_link(&self, link: PendingLink) -> Result<()> {
        let credentials = self.credentials()?;
        let ended = |why| {
            credentials.account.state().link = None;
            self.emit_as(&credentials, AccountNews::LinkEnded(why));
        };
        if !link.accepted {
            if link.started.elapsed() >= LINK_LIFE {
                ended(None);
                return Ok(());
            }
            let result: Value = credentials
                .person()
                .ask(
                    Method::POST,
                    "api/devices/link/poll",
                    json!({"deviceCode":link.device_code}),
                )
                .await?;
            match wire::text(&result, "state")? {
                "pending" => return Ok(()),
                "approved" => {
                    if let Err(error) = self.accept_approval(&credentials, &link, &result).await {
                        if !error.unanswered() {
                            ended(error.user_facing().then(|| error.text()));
                        }
                        return Err(error);
                    }
                    if let Some(link) = &mut credentials.account.state().link {
                        link.accepted = true;
                    }
                }
                "expired" | "cancelled" => {
                    ended(None);
                    return Ok(());
                }
                _ => return Err(invalid("Unsupported device approval result.")),
            }
        }
        let settled = match self.ensure_enrolled().await {
            Err(error) if error.unanswered() => return Err(error),
            settled => settled.and_then(|()| {
                self.credentials()?
                    .enrolled
                    .ok_or_else(|| invalid("Device approval has not become current."))
            }),
        };
        if let Err(error) = settled {
            ended(error.user_facing().then(|| error.text()));
            return Err(error);
        }
        credentials.account.state().link = None;
        for event in self.enrollment_events().await? {
            self.emit_as(&credentials, event);
        }
        Ok(())
    }

    async fn accept_approval(
        &self,
        credentials: &Credentials,
        link: &PendingLink,
        result: &Value,
    ) -> Result<()> {
        let proof = wire::decode_b64(result, "approvalProof", PROOF_LEN)?;
        let bundle = credentials.bundle(&credentials.user_id).await?;
        let root = bundle.root()?;
        if !link.key.proves_approval(
            &credentials.user_id,
            &credentials.keys.device_id,
            &root,
            &proof,
        )? {
            return Err(Error::Trust(text!(
                "The approval did not come from a device that has your code. Request approval again."
            )));
        }
        let verified = self.verify_bundle(&bundle, Some(root)).await?;
        if !device_identity::device_enrolled(&verified, credentials) {
            return Err(untrusted("Approval contained another device's keys."));
        }
        credentials
            .person()
            .tell(
                Method::POST,
                "api/devices/link/ack",
                json!({"deviceCode":link.device_code,"deviceId":credentials.keys.device_id}),
            )
            .await
    }

    async fn linked_device(&self, credentials: &Credentials, shown: &str) -> Result<LinkedDevice> {
        let secret = match (typed_code(shown), scanned_link(shown)) {
            (Some(code), _) => LinkSecret::Typed(code),
            (None, Some(link)) if matches!(link.secret, LinkSecret::Scanned(_)) => {
                return Err(Error::Text(text!(
                    "This code adds a new device. Scan it with the device that you want to add."
                )));
            }
            (None, Some(link)) if link.user_id != credentials.user_id => {
                return Err(another_account());
            }
            (None, Some(link)) => link.secret,
            (None, None) => {
                return Err(Error::Text(text!(
                    "Type the 12 characters of the code that the new device shows."
                )));
            }
        };
        let requests = self.link_requests(credentials).await?;
        let user = credentials.user_id.clone();
        tokio::task::spawn_blocking(move || request_with_secret(&user, &requests, &secret))
            .await
            .map_err(|_| Error::Closed)??
            .ok_or_else(|| {
                Error::Trust(text!("No device that waits for approval has this code. Compare it with the code on the new device."))
            })
    }

    /// What the apps call the device that has this code.
    pub(crate) async fn link_label(&self, shown: &str) -> Result<String> {
        let credentials = self.credentials()?;
        let asking = self.linked_device(&credentials, shown).await?;
        let mut devices = self.trusted_devices(&credentials).await?;
        let mut waiting = self.link_requests(&credentials).await?;
        tell_apart(&mut devices, &mut waiting);
        let listed = waiting
            .into_iter()
            .find(|request| request.request_id == asking.request_id);
        Ok(listed.map_or(asking.label, |request| request.device_label))
    }

    pub(in super::super) async fn approve_link(&self, shown: &str) -> Result<String> {
        let credentials = self.credentials()?;
        let pending = self.linked_device(&credentials, shown).await?;
        self.approve(&credentials, pending).await
    }

    /// The link that adds a device which scans it. It stays the same until it ends.
    pub(in super::super) fn offer_link(&self) -> Result<String> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let account = Arc::clone(&credentials.account);
        let mut state = account.state();
        if let Some(shown) = &state.offer {
            return Ok(shown.secret.link(&credentials.user_id));
        }
        let secret = Arc::new(LinkSecret::scanned()?);
        let link = secret.link(&credentials.user_id);
        state.offer = Some(PendingOffer {
            secret: Arc::clone(&secret),
            started: tokio::time::Instant::now(),
            refused: BTreeSet::new(),
        });
        drop(state);
        self.watch(&credentials.account, LINK_POLL, move |network| {
            let offer = account.offer(&secret);
            async move { Some(network.poll_offer(&offer?).await) }
        });
        Ok(link)
    }

    pub(in super::super) async fn poll_offer(&self, offer: &PendingOffer) -> Result<()> {
        let credentials = self.credentials()?;
        let events = if offer.started.elapsed() >= LINK_LIFE {
            credentials.account.end_offer(offer);
            vec![offer_resolved(DeviceLinkOutcome::Expired, None, None).into()]
        } else if self
            .link_requests(&credentials)
            .await?
            .iter()
            .all(|request| offer.refused.contains(&request.proof))
        {
            Vec::new()
        } else {
            self.device_events().await?
        };
        for event in events {
            self.emit_as(&credentials, event);
        }
        Ok(())
    }

    /// Approves the device that scanned the code which this device shows.
    pub(super) async fn settle_offer(&self, credentials: &Credentials) {
        let account = &credentials.account;
        let Some(offer) = account.state().offer.clone() else {
            return;
        };
        let asked = self.link_requests(credentials).await.and_then(|requests| {
            let unseen = requests
                .iter()
                .filter(|request| !offer.refused.contains(&request.proof));
            let pending = request_with_secret(&credentials.user_id, unseen, &offer.secret)?;
            Ok((requests, pending))
        });
        let pending = match asked {
            Ok((_, Some(pending))) => pending,
            Ok((requests, None)) => {
                let refused = requests.into_iter().map(|request| request.proof).collect();
                let current = &mut account.state().offer;
                if let Some(current) = current.as_mut().filter(|current| current.is(&offer)) {
                    current.refused = refused;
                }
                return;
            }
            Err(error) => {
                tracing::warn!(%error, "the devices that ask for approval were not read for the shown code");
                return;
            }
        };
        let outcome = match self.approve(credentials, pending).await {
            Ok(label) => offer_resolved(DeviceLinkOutcome::Approved, Some(label), None),
            Err(error) if error.unanswered() || !error.user_facing() => return,
            Err(error) => offer_resolved(DeviceLinkOutcome::Cancelled, None, Some(error.text())),
        };
        account.end_offer(&offer);
        self.emit_as(credentials, outcome);
    }

    async fn approve(&self, credentials: &Credentials, pending: LinkedDevice) -> Result<String> {
        let own = &credentials.user_id;
        let verified = self.fetch_identity(credentials, own).await?;
        let new_device = pending.device_id.as_str();
        let approval = pending
            .key
            .approval_proof(own, new_device, &verified.root)?;
        if verified.devices.contains_key(new_device) {
            return Err(Error::Text(text!("This device is already approved.")));
        }
        let mut body = device_identity::sign_addition(
            &verified,
            &device_identity::NewDevice {
                device_id: new_device,
                label: &pending.label,
                signing_public: &pending.signing_public_key,
            },
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
        )?;
        body["requestId"] = json!(pending.request_id);
        body["approvalProof"] = json!(BASE64.encode(approval));
        credentials
            .device()
            .tell(Method::POST, "api/devices/link/approve", body)
            .await?;
        if let Err(error) = self.fetch_identity(credentials, own).await {
            tracing::warn!(%error, "the devices were not read after an approval; they will be read again");
        }
        #[cfg(feature = "host")]
        credentials.account.review_access();
        Ok(pending.label)
    }
}
