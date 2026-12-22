use super::*;
#[cfg(feature = "host")]
use crate::identity::pins::owner_key;
use crate::identity::pins::{Anchor, Root, root_of};

impl BackendClient {
    pub(super) async fn pinned(&self, user_id: &str) -> Result<bool> {
        Ok(self
            .inner
            .state
            .lock()
            .await
            .pins
            .lock()
            .map_err(|_| Error::Closed)?
            .contains(user_id))
    }

    pub(super) async fn bootstrap_identity(
        &self,
        credentials: &Credentials,
    ) -> Result<(IdentityBundle, Root)> {
        if self.pinned(&credentials.user_id).await? {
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
        let _response: Value = self
            .inner
            .http
            .bearer(
                Method::POST,
                "api/me/devices",
                &credentials.token,
                Some(body),
            )
            .await?;
        let bundle = self
            .inner
            .http
            .bearer(Method::GET, "api/me/identity", &credentials.token, None)
            .await?;
        Ok((bundle, root))
    }

    pub(super) async fn enroll_fresh(&self, credentials: &Credentials) -> Result<()> {
        let (bundle, root) = self.bootstrap_identity(credentials).await?;
        if let Err(error) = self.mark_relist(credentials) {
            tracing::warn!(%error, "this device did not note that it lists the friends again");
        }
        let pins = Arc::clone(&self.inner.state.lock().await.pins);
        own_identity(pins, bundle, Some(root), identity::now_ms()).await?;
        Ok(())
    }

    pub(super) async fn prove_possession(
        &self,
        credentials: &Credentials,
        body: &mut Value,
    ) -> Result<()> {
        let challenge: Value = self
            .inner
            .http
            .bearer(
                Method::POST,
                "api/me/devices/challenge",
                &credentials.token,
                None,
            )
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
        if self.settle_enrollment().await? {
            self.start_notifications().await?;
        } else {
            let notifications = self.inner.notifications.lock().await.take();
            if let Some(cancel) = notifications {
                cancel.cancel();
            }
        }
        self.inner.identity_settled.store(true, Ordering::Release);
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
        let (was_enrolled, enrolled) = self.update_credentials(&started, |current| {
            let enrolled = verified
                .as_ref()
                .is_some_and(|verified| device_enrolled(verified, current));
            let was_enrolled = std::mem::replace(&mut current.enrolled, enrolled);
            current.notice = (!enrolled).then_some(notice);
            (was_enrolled, enrolled)
        })?;
        if was_enrolled && !enrolled {
            self.suspend_transports().await;
        } else if !was_enrolled && enrolled {
            #[cfg(feature = "host")]
            for publication in self.inner.publications.lock().await.values() {
                publication.refresh.notify_one();
            }
        }
        #[cfg(feature = "host")]
        self.name_owner(&started.user_id).await?;
        Ok(enrolled)
    }

    #[cfg(feature = "host")]
    async fn name_owner(&self, user: &str) -> Result<()> {
        let pins = Arc::clone(&self.inner.state.lock().await.pins);
        let root = pins.lock().map_err(|_| Error::Closed)?.root(user);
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
        let result = self
            .inner
            .http
            .bearer::<IdentityBundle>(Method::GET, "api/me/identity", &credentials.token, None)
            .await;
        let (bundle, created) = match result {
            Ok(bundle) => (bundle, None),
            Err(Error::Backend { status: 404, .. }) => {
                let (bundle, root) = self.bootstrap_identity(&credentials).await?;
                (bundle, Some(root))
            }
            Err(error) => return Err(error),
        };
        self.check_credentials(&credentials)?;
        if bundle.user_id != credentials.user_id {
            return Err(untrusted(
                "The server sent the trusted devices of another account.",
            ));
        }
        let now = identity::now_ms();
        let pins = Arc::clone(&self.inner.state.lock().await.pins);
        let (credentials, replaced) = self
            .adopt_replaced_identity(credentials, &bundle, &pins)
            .await?;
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
        pins: &Arc<std::sync::Mutex<Pins>>,
    ) -> Result<(Credentials, bool)> {
        {
            let mut guard = pins.lock().map_err(|_| Error::Closed)?;
            if !guard.own_identity_replaced(bundle) {
                return Ok((credentials, false));
            }
            guard.forget(&credentials.user_id)?;
        }
        {
            let mut state = self.inner.state.lock().await;
            state.link = None;
            state.offer = None;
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
        let _response: Value = self
            .inner
            .http
            .device(Method::POST, path, credentials, Some(list))
            .await?;
        Ok(())
    }

    pub(crate) async fn verify_bundle(
        &self,
        bundle: &IdentityBundle,
        root: Option<Root>,
    ) -> Result<VerifiedIdentity> {
        let pins = Arc::clone(&self.inner.state.lock().await.pins);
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
        self.check_credentials(credentials)?;
        if user_id != credentials.user_id {
            return self.friend_identity(credentials, user_id).await;
        }
        let kept = self.kept_identity(credentials, user_id);
        let fresh: Option<(IdentityBundle, String)> = self
            .inner
            .http
            .tagged(
                "api/me/identity",
                credentials,
                false,
                kept.as_ref().map(|kept| kept.tag.as_str()),
            )
            .await?;
        self.check_credentials(credentials)?;
        let verified = match (fresh, kept) {
            (None, Some(kept)) => {
                self.keep_identity(credentials, user_id, &kept.identity, kept.tag);
                kept.identity
            }
            (None, None) => return Err(invalid("The server sent no device identity.")),
            (Some((bundle, tag)), _) => {
                if bundle.user_id != user_id {
                    return Err(untrusted(
                        "Returned device identity belongs to another account.",
                    ));
                }
                let pins = Arc::clone(&self.inner.state.lock().await.pins);
                if pins
                    .lock()
                    .map_err(|_| Error::Closed)?
                    .own_identity_replaced(&bundle)
                {
                    return Err(Error::Trust(text!(
                        "You reset your trusted devices on another device. Approve this device from that device, or start fresh here."
                    )));
                }
                let verified = self.verify_bundle(&bundle, None).await?;
                self.keep_identity(credentials, user_id, &verified, tag);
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
        let kept = self
            .kept_identity(credentials, user_id)
            .filter(|kept| kept.checked.elapsed() < KEPT_IDENTITY);
        let changed = self
            .inner
            .state
            .lock()
            .await
            .changed_friends
            .contains(user_id);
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

    pub(super) fn kept_identity(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Option<KeptIdentity> {
        let now = identity::now_ms();
        self.inner
            .identities
            .lock()
            .ok()?
            .get(user_id)
            .filter(|kept| {
                kept.generation == credentials.generation
                    && kept
                        .identity
                        .list
                        .expires_at_ms
                        .is_none_or(|expiry| now < expiry)
                    && kept
                        .identity
                        .devices
                        .values()
                        .all(|certificate| certificate.is_valid_at(now))
            })
            .cloned()
    }

    pub(in crate::network) fn keep_identity(
        &self,
        credentials: &Credentials,
        user_id: &str,
        identity: &VerifiedIdentity,
        tag: String,
    ) {
        if tag.is_empty() {
            return;
        }
        if let Ok(mut kept) = self.inner.identities.lock() {
            kept.retain(|_, kept| kept.generation == credentials.generation);
            kept.insert(
                user_id.to_owned(),
                KeptIdentity {
                    generation: credentials.generation,
                    identity: identity.clone(),
                    tag,
                    checked: tokio::time::Instant::now(),
                },
            );
        }
    }

    pub(super) fn forget_identity(&self, user_id: &str) {
        if let Ok(mut kept) = self.inner.identities.lock() {
            kept.remove(user_id);
        }
    }

    pub(super) async fn without_blocked_devices(
        &self,
        user_id: &str,
        mut verified: VerifiedIdentity,
    ) -> Result<VerifiedIdentity> {
        let mut state = self.inner.state.lock().await;
        let mut pending = state.blocked_devices.clone();
        pending.retain(|(user, device)| {
            user != user_id
                || verified
                    .list
                    .entries
                    .iter()
                    .any(|entry| &entry.device_id == device)
        });
        if pending != state.blocked_devices {
            kodosi_os::fs::write_private(
                &self
                    .inner
                    .config
                    .data_root
                    .join("network/pending-device-removals.json"),
                &serde_json::to_vec(&pending)?,
            )?;
            state.blocked_devices = pending;
        }
        verified.devices.retain(|device, _| {
            !state
                .blocked_devices
                .contains(&(user_id.to_owned(), device.clone()))
        });
        drop(state);
        Ok(verified)
    }

    pub(super) async fn block_device(&self, user_id: &str, device_id: &str) -> Result<()> {
        let mut state = self.inner.state.lock().await;
        let mut pending = state.blocked_devices.clone();
        if pending.len() >= 256 && !pending.contains(&(user_id.to_owned(), device_id.to_owned())) {
            return Err(Error::Busy);
        }
        pending.insert((user_id.to_owned(), device_id.to_owned()));
        kodosi_os::fs::write_private(
            &self
                .inner
                .config
                .data_root
                .join("network/pending-device-removals.json"),
            &serde_json::to_vec(&pending)?,
        )?;
        state.blocked_devices = pending;
        drop(state);
        Ok(())
    }
}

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

#[derive(Clone)]
pub(crate) struct KeptIdentity {
    generation: u64,
    pub(super) identity: VerifiedIdentity,
    pub(super) tag: String,
    checked: tokio::time::Instant,
}
