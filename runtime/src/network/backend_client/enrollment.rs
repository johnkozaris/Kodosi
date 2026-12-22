use std::time::Instant;

use serde::Deserialize;

use super::*;
use crate::identity::{
    ML_DSA_65_PUBLIC_KEY_LEN,
    link_code::{
        LinkIdentity, LinkKey, LinkSecret, NONCE_LEN, PROOF_LEN, ScannedLink, new_code,
        scanned_link, typed_code,
    },
    pins::decode,
};

const LINK_REQUESTS: usize = 5;
pub(super) const LINK_LIFE: Duration = Duration::from_mins(10);
const LINK_POLL: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(crate) struct PendingLink {
    pub(super) device_code: String,
    pub(super) request_id: String,
    pub(super) key: Arc<LinkKey>,
    pub(super) started: Instant,
    pub(super) accepted: bool,
}

#[derive(Clone)]
pub(crate) struct PendingOffer {
    secret: Arc<LinkSecret>,
    started: tokio::time::Instant,
    refused: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LinkRequest {
    request_id: Uuid,
    device_id: String,
    device_label: String,
    signing_public_key: String,
    nonce: String,
    proof: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingReset {
    request_id: String,
    device_id: String,
    device_label: String,
    ready_at_ms: i64,
    ready: bool,
}

pub(super) struct LinkedDevice {
    request_id: Uuid,
    pub(super) device_id: String,
    label: String,
    signing_public_key: Vec<u8>,
    key: LinkKey,
}

pub(super) fn request_with_secret<'a>(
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

fn another_account() -> Error {
    Error::Text(text!(
        "This code is from another account. Sign in to the same account on both devices."
    ))
}

impl BackendClient {
    pub(super) async fn enrollment_events(&self) -> Result<Vec<NetworkEvent>> {
        let credentials = self.credentials()?;
        let mut events = vec![self.ready_event(&credentials.identity()).into()];
        events.extend(self.device_events().await?);
        Ok(events)
    }

    pub(super) async fn device_events(&self) -> Result<Vec<NetworkEvent>> {
        let credentials = self.credentials()?;
        self.settle_offer(&credentials).await;
        let devices = if self.pinned(&credentials.user_id)? {
            match self
                .fetch_identity_with(&credentials, &credentials.user_id)
                .await
            {
                Ok(verified) => verified.devices.values().map(|cert|json!({"deviceId":cert.device_id,"label":cert.device_label,"certIssuedAtMs":cert.issued_at_ms,"recoveryKey":identity::recovery::is_recovery_device(&cert.device_id)})).collect(),
                Err(Error::Invalid { .. } | Error::Trust(_) | Error::Backend { status: 404, .. })
                    if !credentials.enrolled =>
                {
                    Vec::new()
                }
                Err(Error::Trust(reason)) => {
                    if self.settle_enrollment().await? {
                        return Err(Error::Trust(reason));
                    }
                    return Box::pin(self.enrollment_events()).await;
                }
                Err(error) => return Err(error),
            }
        } else {
            Vec::new()
        };
        let reset = self.pending_reset(&credentials).await?.map(|reset| json!({"resetId":reset.request_id,"deviceLabel":reset.device_label,"thisDevice":reset.device_id == credentials.keys.device_id,"readyAtMs":reset.ready_at_ms}));
        let mut result = vec![
            json!({"type":"devices.list","selfDeviceId":credentials.keys.device_id,"localDeviceEnrolled":credentials.enrolled,"notice":credentials.notice,"devices":devices,"reset":reset}).into(),
        ];
        if credentials.enrolled {
            let requests = self
                .link_requests(&credentials)
                .await?
                .into_iter()
                .map(|request| json!({"requestId":request.request_id,"deviceLabel":request.device_label}))
                .collect::<Vec<_>>();
            result.push(json!({"type":"devices.link.snapshot","requests":requests}).into());
        }
        Ok(result)
    }

    pub(super) async fn device_events_after_change(&self) -> Vec<NetworkEvent> {
        self.device_events().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the devices were not read after a change; the next notice of a change reads them");
            Vec::new()
        })
    }

    async fn reapproval_credentials(&self) -> Result<Credentials> {
        let credentials = self.credentials()?;
        if credentials.enrolled || !self.pinned(&credentials.user_id)? {
            return Ok(credentials);
        }
        match self
            .fetch_identity_with(&credentials, &credentials.user_id)
            .await
        {
            Err(Error::Invalid { .. } | Error::Trust(_) | Error::Backend { status: 404, .. }) => {
                return Err(Error::Text(text!(
                    "No device of this account can approve this device now. Start fresh on this device."
                )));
            }
            result => result?,
        };
        if !self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .is_revoked(&credentials.user_id, &credentials.keys.device_id)
        {
            return Ok(credentials);
        }
        credentials.account.state().link = None;
        self.replace_local_keys(credentials).await
    }

    pub(super) async fn replace_local_keys(&self, credentials: Credentials) -> Result<Credentials> {
        let user = credentials.user_id.clone();
        let previous = credentials.keys.device_id.clone();
        let keys = Arc::new(
            self.inner
                .secrets
                .run(credentials.account.lifetime.clone(), move |store| {
                    DeviceKeys::replace_revoked(store, &user, &previous)
                })
                .await?,
        );
        credentials.check()?;
        let mut kept = self.inner.kept.lock().await;
        kept.friend_lists.forget(&credentials.user_id)?;
        drop(kept);
        self.forget_relist()?;
        self.update_credentials(&credentials.account, |current| {
            current.keys = keys;
            current.enrolled = false;
            current.clone()
        })
    }

    pub(super) async fn reset_devices(&self) -> Result<Vec<NetworkEvent>> {
        let mut credentials = self.credentials()?;
        if credentials.enrolled {
            return Err(Error::Text(text!(
                "This device is already trusted. Remove other devices from Settings instead."
            )));
        }
        let reset = match self.request_reset(&credentials).await {
            Err(Error::Backend { status: 409, .. }) => {
                credentials = self.replace_local_keys(credentials).await?;
                self.request_reset(&credentials).await?
            }
            result => result?,
        };
        if reset.is_some_and(|reset| !reset.ready) {
            return self.device_events().await;
        }
        credentials.account.state().link = None;
        self.inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .forget(&credentials.user_id)?;
        self.enroll_fresh(&credentials).await?;
        self.ensure_enrolled().await?;
        if !self.credentials()?.enrolled {
            return Err(Error::Text(text!(
                "Kodosi could not trust this device after the reset."
            )));
        }
        if let Err(error) = self.relist_friends(&self.credentials()?).await {
            tracing::warn!(%error, "the friends were not listed again after starting fresh");
        }
        let mut events = self.enrollment_events().await?;
        events.push(self.session_event().await?);
        Ok(events)
    }

    async fn request_reset(&self, credentials: &Credentials) -> Result<Option<PendingReset>> {
        credentials.person().ask(Method::POST, "api/me/identity/reset", json!({"deviceId":credentials.keys.device_id,"deviceLabel":host_label(),"signingPublicKey":BASE64.encode(credentials.keys.signing_public())}))
            .await
    }

    async fn pending_reset(&self, credentials: &Credentials) -> Result<Option<PendingReset>> {
        match credentials.person().get("api/me/identity/reset").await {
            Ok(reset) => Ok(Some(reset)),
            Err(Error::Backend { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn cancel_reset(&self, reset: &str) -> Result<()> {
        let credentials = self.credentials()?;
        credentials
            .person()
            .tell(
                Method::DELETE,
                &format!("api/me/identity/reset/{}", path_segment(reset)?),
                Value::Null,
            )
            .await?;
        Ok(())
    }

    pub(super) async fn start_link(&self, scanned: Option<&str>) -> Result<Done> {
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
                let link = secret.link(&credentials.user_id);
                (json!({"qr":qr_code::rows(&link),"code":code}), LINK_POLL)
            }
            LinkSecret::Scanned(_) => (Value::Null, LINK_POLL / 2),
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
        Ok(Done::with(shown))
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

    async fn link_requests(&self, credentials: &Credentials) -> Result<Vec<LinkRequest>> {
        credentials.device().get("api/devices/link/requests").await
    }

    pub(super) async fn cancel_link(&self) -> Result<()> {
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
        let resolved = |outcome: &str| {
            credentials.account.state().link = None;
            self.emit_as(
                &credentials,
                json!({"type":"devices.link.selfResolved","outcome":outcome}),
            );
        };
        if !link.accepted {
            if link.started.elapsed() >= LINK_LIFE {
                resolved("expired");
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
                            resolved("cancelled");
                        }
                        return Err(error);
                    }
                    if let Some(link) = &mut credentials.account.state().link {
                        link.accepted = true;
                    }
                }
                state @ ("expired" | "cancelled") => {
                    resolved(state);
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
            resolved("cancelled");
            return Err(error);
        }
        resolved("approved");
        let ready = self.ready_event(&self.credentials()?.identity());
        self.emit_as(&credentials, ready);
        for event in self.device_events().await? {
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
        let bundle = self.own_bundle(credentials).await?;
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
            .await?;
        Ok(())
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

    pub(crate) async fn link_label(&self, shown: &str) -> Result<String> {
        let credentials = self.credentials()?;
        Ok(self.linked_device(&credentials, shown).await?.label)
    }

    pub(super) async fn approve_link(&self, shown: &str) -> Result<String> {
        let credentials = self.credentials()?;
        let pending = self.linked_device(&credentials, shown).await?;
        self.approve(&credentials, pending).await
    }

    /// The link that adds a device which scans it. It stays the same until it ends.
    pub(super) fn offer_link(&self) -> Result<String> {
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

    pub(super) async fn poll_offer(&self, offer: &PendingOffer) -> Result<()> {
        let credentials = self.credentials()?;
        let events = if offer.started.elapsed() >= LINK_LIFE {
            credentials.account.end_offer(offer);
            vec![json!({"type":"devices.link.offerResolved","outcome":"expired"}).into()]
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
    async fn settle_offer(&self, credentials: &Credentials) {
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
        let mut outcome = json!({"type":"devices.link.offerResolved"});
        match self.approve(credentials, pending).await {
            Ok(label) => {
                outcome["outcome"] = json!("approved");
                outcome["deviceLabel"] = json!(label);
            }
            Err(error) if error.unanswered() || !error.user_facing() => return,
            Err(error) => {
                outcome["outcome"] = json!("cancelled");
                outcome["message"] = json!(error.text());
            }
        }
        account.end_offer(&offer);
        self.emit_as(credentials, outcome);
    }

    async fn approve(&self, credentials: &Credentials, pending: LinkedDevice) -> Result<String> {
        let verified = self.fetch_identity(&credentials.user_id).await?;
        let new_device = pending.device_id.as_str();
        let approval =
            pending
                .key
                .approval_proof(&credentials.user_id, new_device, &verified.root)?;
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
        if let Err(error) = self.fetch_identity(&credentials.user_id).await {
            tracing::warn!(%error, "the devices were not read after an approval; they will be read again");
        }
        #[cfg(feature = "host")]
        credentials.account.review_access();
        Ok(pending.label)
    }

    pub(super) async fn reconcile_device_removals(&self) -> Result<()> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(());
        }
        let pending = self
            .inner
            .kept
            .lock()
            .await
            .blocked_devices
            .iter()
            .filter(|(user, _)| user == &credentials.user_id)
            .map(|(_, device)| device.clone())
            .collect::<Vec<_>>();
        for device in pending {
            self.revoke_device(&device).await?;
        }
        Ok(())
    }

    pub(super) async fn revoke_device(&self, id: &str) -> Result<()> {
        let credentials = self.credentials()?;
        if id == credentials.keys.device_id {
            return Err(Error::Text(text!(
                "Remove this device from another approved device."
            )));
        }
        if let Err(error) = self.resign_friends(&credentials).await {
            tracing::warn!(%error, "the friend list keeps the signature of the removed device");
        }
        let verified = self.fetch_identity(&credentials.user_id).await?;
        let mut entries = verified.list.entries.clone();
        entries.retain(|entry| entry.device_id != id);
        if entries.len() == verified.list.entries.len() {
            return Ok(());
        }
        let list = device_identity::next_list(
            &verified,
            entries,
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
            verified.list.successor_issued_at(identity::now_ms())?,
        )?;
        self.block_device(&credentials.user_id, id).await?;
        #[cfg(feature = "host")]
        credentials.account.review_access();
        self.send_list(&credentials, list).await?;
        self.fetch_identity(&credentials.user_id).await?;
        #[cfg(feature = "host")]
        credentials.account.review_access();
        Ok(())
    }
}
