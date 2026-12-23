use super::*;
#[cfg(feature = "host")]
use crate::identity::pins::owner_key;
use crate::identity::pins::{Anchor, Root, root_of};

impl BackendClient {
    pub(super) fn pinned(&self, user_id: &str) -> Result<bool> {
        Ok(self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .contains(user_id))
    }

    pub(super) async fn bootstrap_identity(
        &self,
        credentials: &Credentials,
    ) -> Result<(IdentityBundle, Root)> {
        if self.pinned(&credentials.user_id)? {
            return Err(Error::Trust(text!(
                "The server has no trusted devices for this account, but this device knows some."
            )));
        }
        let now = identity::now_ms();
        let cert = build_self_cert(
            &credentials.user_id,
            &credentials.keys.device_id,
            &host_label(),
            credentials.keys.signing_key(),
            now,
            None,
        )?;
        let root = root_of(&cert.body_bytes);
        let list = build_bootstrap_list(
            &credentials.user_id,
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
            now,
            Some(now + DEVICE_LIST_LIFE_MS),
        )?;
        let mut body = json!({
            "deviceCertificate":BASE64.encode(cert.body_bytes),"deviceCertificateSignature":BASE64.encode(cert.signature),
            "signedDeviceList":BASE64.encode(list.body_bytes),"signedDeviceListSignature":BASE64.encode(list.signature),
        });
        self.prove_possession(credentials, &mut body).await?;
        credentials
            .person()
            .tell(Method::POST, "api/me/devices", body)
            .await?;
        Ok((self.own_bundle(credentials).await?, root))
    }

    /// What the server says about this account's devices. Nothing is checked yet except whose they are.
    pub(super) async fn own_bundle(&self, credentials: &Credentials) -> Result<IdentityBundle> {
        let bundle: IdentityBundle = credentials.person().get("api/me/identity").await?;
        credentials.check()?;
        if bundle.user_id != credentials.user_id {
            return Err(untrusted(
                "The server sent the trusted devices of another account.",
            ));
        }
        Ok(bundle)
    }

    pub(super) async fn enroll_fresh(&self, credentials: &Credentials) -> Result<()> {
        let (bundle, root) = self.bootstrap_identity(credentials).await?;
        if let Err(error) = self.mark_relist(credentials) {
            tracing::warn!(%error, "this device did not note that it lists the friends again");
        }
        let pins = Arc::clone(&self.inner.pins);
        own_identity(pins, bundle, Some(root), identity::now_ms()).await?;
        Ok(())
    }

    pub(super) async fn prove_possession(
        &self,
        credentials: &Credentials,
        body: &mut Value,
    ) -> Result<()> {
        let challenge: Value = credentials
            .person()
            .ask(Method::POST, "api/me/devices/challenge", Value::Null)
            .await?;
        let signature = crypto::sign_pop_challenge(
            credentials.keys.signing_key(),
            &wire::decode_b64(&challenge, "challengeBytes", 32)?,
        )?;
        body["deviceId"] = json!(credentials.keys.device_id);
        body["signingPublicKey"] = json!(BASE64.encode(credentials.keys.signing_public()));
        body["challengeId"] = challenge["challengeId"].clone();
        body["popSignature"] = json!(BASE64.encode(signature));
        Ok(())
    }

    pub(super) async fn ensure_enrolled(&self) -> Result<()> {
        let account = self.account();
        if self.settle_enrollment().await? {
            self.start_notifications().await?;
        } else if let Some(notices) = account.state().notices.take() {
            notices.cancel();
        }
        account.state().settled = true;
        Ok(())
    }

    pub(super) async fn settle_enrollment(&self) -> Result<bool> {
        let started = self.credentials()?;
        let (verified, notice) = match self.own_standing(started.clone()).await {
            Ok((verified, true)) => (
                verified,
                text!(
                    "You reset your trusted devices on another device. Approve this device from that device, or start fresh here."
                ),
            ),
            Ok((verified, false)) => (
                verified,
                text!("Approve this device from one of your existing devices."),
            ),
            Err(Error::Invalid { reason }) => {
                tracing::warn!(%reason, "the trusted devices of this account are not readable");
                (
                    None,
                    text!(
                        "This version of Kodosi cannot read the trusted devices of this account. Start fresh on this device, then approve your other devices again."
                    ),
                )
            }
            Err(Error::Trust(reason)) => {
                tracing::warn!(%reason, "the trusted devices of this account are not confirmed");
                (
                    None,
                    text!(
                        "{reason} Approve this device from another device, or start fresh here.",
                        reason = reason
                    ),
                )
            }
            Err(error) => return Err(error),
        };
        let account = &started.account;
        let (was_enrolled, enrolled) = self.update_credentials(account, |current| {
            let enrolled = verified
                .as_ref()
                .is_some_and(|verified| device_enrolled(verified, current));
            let was_enrolled = std::mem::replace(&mut current.enrolled, enrolled);
            current.notice = (!enrolled).then_some(notice);
            (was_enrolled, enrolled)
        })?;
        if was_enrolled && !enrolled {
            account.suspend_transports();
        } else if !was_enrolled && enrolled {
            #[cfg(feature = "host")]
            account.review_access();
        }
        #[cfg(feature = "host")]
        self.name_owner(&started.user_id)?;
        Ok(enrolled)
    }

    #[cfg(feature = "host")]
    fn name_owner(&self, user: &str) -> Result<()> {
        let root = self
            .inner
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .root(user);
        let key = root.map(|root| owner_key(&self.inner.config.issuer, user, &root));
        self.inner.owner.send_if_modified(|owner| {
            let changed = *owner != key;
            *owner = key;
            changed
        });
        Ok(())
    }

    async fn own_standing(
        &self,
        credentials: Credentials,
    ) -> Result<(Option<VerifiedIdentity>, bool)> {
        let (bundle, created) = match self.own_bundle(&credentials).await {
            Ok(bundle) => (bundle, None),
            Err(Error::Backend { status: 404, .. }) => {
                let (bundle, root) = self.bootstrap_identity(&credentials).await?;
                (bundle, Some(root))
            }
            Err(error) => return Err(error),
        };
        let now = identity::now_ms();
        let (credentials, replaced) = self.adopt_replaced_identity(credentials, &bundle).await?;
        let pins = Arc::clone(&self.inner.pins);
        let mut verified = own_identity(pins, bundle, created, now).await?;
        if let Some(current) = verified.as_ref().filter(|current| {
            device_enrolled(current, &credentials)
                && current
                    .list
                    .expires_at_ms
                    .is_some_and(|expiry| expiry <= now + 6 * 60 * 60_000)
        }) {
            self.renew_device_list(&credentials, current, now).await?;
            verified = Some(self.fetch_identity(&credentials.user_id).await?);
        }
        if verified.as_ref().is_some_and(|verified| {
            verified
                .list
                .expires_at_ms
                .is_some_and(|expiry| expiry <= now)
        }) {
            return Err(Error::Trust(text!(
                "The list of trusted devices needs renewal from an approved device."
            )));
        }
        Ok((verified, replaced))
    }

    async fn adopt_replaced_identity(
        &self,
        credentials: Credentials,
        bundle: &IdentityBundle,
    ) -> Result<(Credentials, bool)> {
        {
            let mut pins = self.inner.pins.lock().map_err(|_| Error::Closed)?;
            if !pins.own_identity_replaced(bundle) {
                return Ok((credentials, false));
            }
            pins.forget(&credentials.user_id)?;
        }
        {
            let mut state = credentials.account.state();
            (state.link, state.offer) = (None, None);
        }
        Ok((self.replace_local_keys(credentials).await?, true))
    }

    pub(super) async fn renew_device_list(
        &self,
        credentials: &Credentials,
        verified: &VerifiedIdentity,
        now: u64,
    ) -> Result<()> {
        let list = next_list(
            verified,
            verified.list.entries.clone(),
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
            verified.list.successor_issued_at(now)?,
        )?;
        let mut renewal = credentials.clone();
        renewal.enrolled = true;
        match self.send_list(&renewal, list).await {
            Err(Error::Backend { status: 409, .. }) => Ok(()),
            sent => sent,
        }
    }

    pub(super) async fn send_list(&self, credentials: &Credentials, list: Value) -> Result<()> {
        let path = "api/me/identity/device-list";
        credentials.device().tell(Method::POST, path, list).await?;
        Ok(())
    }

    pub(crate) async fn verify_bundle(
        &self,
        bundle: &IdentityBundle,
        root: Option<Root>,
    ) -> Result<VerifiedIdentity> {
        let pins = Arc::clone(&self.inner.pins);
        let bundle = bundle.clone();
        tokio::task::spawn_blocking(move || {
            let anchor = root.as_ref().map_or(Anchor::Pinned, Anchor::Root);
            pins.lock()
                .map_err(|_| Error::Closed)?
                .verify(&bundle, anchor, identity::now_ms())
        })
        .await
        .map_err(|_| Error::Closed)?
    }

    pub(crate) async fn fetch_identity(&self, user_id: &str) -> Result<VerifiedIdentity> {
        let credentials = self.credentials()?;
        self.fetch_identity_with(&credentials, user_id).await
    }

    pub(crate) async fn fetch_identity_with(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<VerifiedIdentity> {
        credentials.check()?;
        if user_id != credentials.user_id {
            return self.friend_identity(credentials, user_id).await;
        }
        let kept = credentials.account.kept_identity(user_id);
        let fresh: Option<(IdentityBundle, String)> = credentials
            .person()
            .changed(
                "api/me/identity",
                kept.as_ref().map(|kept| kept.tag.as_str()),
            )
            .await?;
        credentials.check()?;
        let verified = match (fresh, kept) {
            (None, Some(kept)) => {
                credentials
                    .account
                    .keep_identity(user_id, &kept.identity, kept.tag);
                kept.identity
            }
            (None, None) => return Err(invalid("The server sent no device identity.")),
            (Some((bundle, tag)), _) => {
                if bundle.user_id != user_id {
                    return Err(untrusted(
                        "Returned device identity belongs to another account.",
                    ));
                }
                if self
                    .inner
                    .pins
                    .lock()
                    .map_err(|_| Error::Closed)?
                    .own_identity_replaced(&bundle)
                {
                    return Err(Error::Trust(text!(
                        "You reset your trusted devices on another device. Approve this device from that device, or start fresh here."
                    )));
                }
                let verified = self.verify_bundle(&bundle, None).await?;
                credentials.account.keep_identity(user_id, &verified, tag);
                verified
            }
        };
        self.without_blocked_devices(user_id, verified).await
    }

    pub(crate) async fn known_identity(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<VerifiedIdentity> {
        let kept = credentials
            .account
            .kept_identity(user_id)
            .filter(|kept| kept.checked.elapsed() < KEPT_IDENTITY);
        let changed = credentials.account.identity_changed(user_id);
        match kept {
            Some(kept) if !changed => self.without_blocked_devices(user_id, kept.identity).await,
            _ => self.fetch_identity_with(credentials, user_id).await,
        }
    }

    /// The devices of a person as they are now. In a project, the project says who that person is.
    pub(crate) async fn current_identity(
        &self,
        credentials: &Credentials,
        project: Option<Uuid>,
        user: &str,
    ) -> Result<VerifiedIdentity> {
        match project.filter(|_| user != credentials.user_id) {
            Some(project) => self.project_identity(credentials, project, user).await,
            None => self.fetch_identity_with(credentials, user).await,
        }
    }

    /// The key of an approved device. A device that is not known yet is looked up again.
    pub(crate) async fn device_key(
        &self,
        credentials: &Credentials,
        project: Option<Uuid>,
        user: &str,
        device: &str,
    ) -> Result<Option<Vec<u8>>> {
        if identity::recovery::is_recovery_device(device) {
            return Ok(None);
        }
        let key = |identity: VerifiedIdentity| {
            let certificate = identity.devices.get(device)?;
            Some(certificate.sig_public_key.clone())
        };
        if project.is_none() || user == credentials.user_id {
            let known = self.known_identity(credentials, user).await?;
            if let Some(known) = key(known) {
                return Ok(Some(known));
            }
        }
        let current = self.current_identity(credentials, project, user).await?;
        Ok(key(current))
    }

    pub(super) async fn without_blocked_devices(
        &self,
        user_id: &str,
        mut verified: VerifiedIdentity,
    ) -> Result<VerifiedIdentity> {
        let mut kept = self.inner.kept.lock().await;
        let mut pending = kept.blocked_devices.clone();
        pending.retain(|(user, device)| {
            user != user_id
                || verified
                    .list
                    .entries
                    .iter()
                    .any(|entry| &entry.device_id == device)
        });
        if pending != kept.blocked_devices {
            self.keep_blocked(&mut kept, pending)?;
        }
        verified.devices.retain(|device, _| {
            !kept
                .blocked_devices
                .contains(&(user_id.to_owned(), device.clone()))
        });
        drop(kept);
        Ok(verified)
    }

    pub(super) async fn block_device(&self, user_id: &str, device_id: &str) -> Result<()> {
        let mut kept = self.inner.kept.lock().await;
        let mut pending = kept.blocked_devices.clone();
        if pending.len() >= 256 && !pending.contains(&(user_id.to_owned(), device_id.to_owned())) {
            return Err(Error::Busy);
        }
        pending.insert((user_id.to_owned(), device_id.to_owned()));
        self.keep_blocked(&mut kept, pending)
    }

    fn keep_blocked(&self, kept: &mut Kept, pending: BTreeSet<(String, String)>) -> Result<()> {
        let file = self.inner.config.data_root.join(BLOCKED_DEVICES);
        kodosi_os::fs::write_private(&file, &serde_json::to_vec(&pending)?)?;
        kept.blocked_devices = pending;
        Ok(())
    }
}

pub(super) const BLOCKED_DEVICES: &str = "network/pending-device-removals.json";

async fn own_identity(
    pins: Arc<std::sync::Mutex<Pins>>,
    bundle: IdentityBundle,
    created: Option<Root>,
    now: u64,
) -> Result<Option<VerifiedIdentity>> {
    tokio::task::spawn_blocking(move || {
        let mut pins = pins.lock().map_err(|_| Error::Closed)?;
        match created {
            Some(root) => pins.verify(&bundle, Anchor::Root(&root), now).map(Some),
            None if pins.contains(&bundle.user_id) => {
                pins.verify_for_renewal(&bundle, now).map(Some)
            }
            None => Ok(None),
        }
    })
    .await
    .map_err(|_| Error::Closed)?
}

const DEVICE_LIST_LIFE_MS: u64 = 24 * 60 * 60_000;

/// The signed list of devices that follows the one that this device trusts.
pub(super) fn next_list(
    verified: &VerifiedIdentity,
    entries: Vec<DeviceListEntry>,
    signer_device_id: &str,
    signer: &aws_lc_rs::signature::PqdsaKeyPair,
    issued: u64,
) -> Result<Value> {
    let list = build_replacement_list(
        &verified.list.user_id,
        verified.generation,
        &verified.list.entries,
        entries,
        signer_device_id,
        signer,
        issued,
        Some(issued + DEVICE_LIST_LIFE_MS),
    )?;
    Ok(json!({
        "signedDeviceList": BASE64.encode(list.body_bytes),
        "signedDeviceListSignature": BASE64.encode(list.signature),
    }))
}

pub(super) struct NewDevice<'a> {
    pub(super) device_id: &'a str,
    pub(super) label: &'a str,
    pub(super) signing_public: &'a [u8],
}

pub(super) fn sign_addition(
    verified: &VerifiedIdentity,
    device: &NewDevice<'_>,
    signer_device_id: &str,
    signer: &aws_lc_rs::signature::PqdsaKeyPair,
) -> Result<Value> {
    let issued = verified.list.successor_issued_at(identity::now_ms())?;
    let cert = build_cert_for(
        &verified.list.user_id,
        device.device_id,
        device.label,
        device.signing_public,
        signer_device_id,
        signer,
        issued,
        None,
    )?;
    let mut entries = verified.list.entries.clone();
    entries.push(DeviceListEntry {
        device_id: device.device_id.to_owned(),
        signer_device_id: signer_device_id.to_owned(),
    });
    let mut body = next_list(verified, entries, signer_device_id, signer, issued)?;
    body["deviceCertificate"] = json!(BASE64.encode(cert.body_bytes));
    body["deviceCertificateSignature"] = json!(BASE64.encode(cert.signature));
    Ok(body)
}

pub(super) fn device_enrolled(verified: &VerifiedIdentity, credentials: &Credentials) -> bool {
    verified
        .devices
        .get(&credentials.keys.device_id)
        .is_some_and(|cert| cert.sig_public_key == credentials.keys.signing_public())
}

const KEPT_IDENTITY: Duration = Duration::from_mins(10);

/// The devices of a person as this device last verified them, and the server's tag of that answer.
#[derive(Clone)]
pub(super) struct KeptIdentity {
    pub(super) identity: VerifiedIdentity,
    pub(super) tag: String,
    checked: tokio::time::Instant,
}

impl Account {
    pub(super) fn kept_identity(&self, user_id: &str) -> Option<KeptIdentity> {
        let kept = self.state().identities.get(user_id).cloned()?;
        let now = identity::now_ms();
        let list_ends = kept.identity.list.expires_at_ms;
        let mut devices = kept.identity.devices.values();
        (list_ends.is_none_or(|end| now < end)
            && devices.all(|certificate| certificate.is_valid_at(now)))
        .then_some(kept)
    }

    pub(in crate::network) fn keep_identity(
        &self,
        user_id: &str,
        identity: &VerifiedIdentity,
        tag: String,
    ) {
        if tag.is_empty() {
            return;
        }
        let kept = KeptIdentity {
            identity: identity.clone(),
            tag,
            checked: tokio::time::Instant::now(),
        };
        self.state().identities.insert(user_id.to_owned(), kept);
    }

    /// A friend has another identity than the one that this person trusts.
    pub(super) fn identity_changed(&self, user_id: &str) -> bool {
        self.state().changed_friends.contains(user_id)
    }
}
