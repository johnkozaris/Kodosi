//! Gives this device its place in the person's identity, and checks the identity of others.

use std::{
    collections::BTreeSet,
    sync::{Arc, MutexGuard},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{BackendClient, Kept, account::Account, host_label, path_segment};
use crate::{
    identity::{
        self,
        device_cert::{build_cert_for, build_self_cert},
        pins::{Anchor, IdentityBundle, Pins, Root, VerifiedIdentity, root_of},
        signed_device_list::{DeviceListEntry, build_bootstrap_list, build_replacement_list},
    },
    network::{Error, Result, http::Credentials, invalid, proofs, untrusted, wire},
};

#[cfg(feature = "host")]
use crate::identity::pins::owner_key;

impl BackendClient {
    /// The identities that this device trusts.
    pub(super) fn pins(&self) -> Result<MutexGuard<'_, Pins>> {
        self.inner.pins.lock().map_err(|_| Error::Closed)
    }

    /// Checking signatures takes long, so it runs away from the tasks that must not wait.
    async fn check_with_pins<T: Send + 'static>(
        &self,
        check: impl FnOnce(&mut Pins) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let network = self.clone();
        tokio::task::spawn_blocking(move || check(&mut *network.pins()?))
            .await
            .map_err(|_| Error::Closed)?
    }

    pub(super) async fn bootstrap_identity(
        &self,
        credentials: &Credentials,
    ) -> Result<(IdentityBundle, Root)> {
        if self.pins()?.contains(&credentials.user_id) {
            return Err(Error::Trust(text!(
                "The server has no trusted devices for this account, but this device knows some."
            )));
        }
        let now = crate::clock::now_ms();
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
        Ok((credentials.bundle(&credentials.user_id).await?, root))
    }

    pub(super) async fn enroll_fresh(&self, credentials: &Credentials) -> Result<()> {
        // First, because the answer of the server can get lost, and then the device finds itself in the account later.
        if let Err(error) = self.mark_relist(credentials) {
            tracing::warn!(%error, "this device did not note that it lists the friends again");
        }
        let (bundle, root) = self.bootstrap_identity(credentials).await?;
        self.verify_bundle(&bundle, Some(root)).await.map(drop)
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
        let signature = proofs::sign_challenge(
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
                Some(text!(
                    "You reset your trusted devices on another device. Approve this device from that device, or start fresh here."
                )),
            ),
            Ok((verified, false)) => (verified, None),
            Err(Error::Invalid { reason }) => {
                tracing::warn!(%reason, "the trusted devices of this account are not readable");
                (
                    None,
                    Some(text!(
                        "This version of Kodosi cannot read the trusted devices of this account. Start fresh on this device, then approve your other devices again."
                    )),
                )
            }
            Err(Error::Trust(reason)) => {
                tracing::warn!(%reason, "the trusted devices of this account are not confirmed");
                (
                    None,
                    Some(text!(
                        "{reason} Approve this device from another device, or start fresh here.",
                        reason = reason
                    )),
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
            current.notice = notice.filter(|_| !enrolled);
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
        let root = self.pins()?.root(user);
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
        let (bundle, created) = match credentials.bundle(&credentials.user_id).await {
            Ok(bundle) => (bundle, None),
            Err(Error::Backend { status: 404, .. }) => {
                let (bundle, root) = self.bootstrap_identity(&credentials).await?;
                (bundle, Some(root))
            }
            Err(error) => return Err(error),
        };
        let now = crate::clock::now_ms();
        let (credentials, replaced) = self.adopt_replaced_identity(credentials, &bundle).await?;
        let own = Arc::clone(&credentials.keys);
        let mut verified = self
            .check_with_pins(move |pins| {
                if pins.contains(&bundle.user_id) {
                    return pins
                        .verify_for_renewal(&bundle, Anchor::Pinned, now)
                        .map(Some);
                }
                // The server can have taken this device as the first one of the account, and its answer got lost.
                let begun = || bundle.begun_by(&own.device_id, own.signing_public());
                let Some(root) = created.or_else(begun) else {
                    return Ok(None);
                };
                pins.verify_for_renewal(&bundle, Anchor::Root(&root), now)
                    .map(Some)
            })
            .await?;
        let soon = now + 6 * 60 * 60_000;
        if let Some(current) = verified.as_ref().filter(|current| {
            device_enrolled(current, &credentials) && current.list.has_ended(soon)
        }) {
            self.renew_device_list(&credentials, current, now).await?;
            verified = Some(
                self.fetch_identity(&credentials, &credentials.user_id)
                    .await?,
            );
        }
        if verified
            .as_ref()
            .is_some_and(|verified| verified.list.has_ended(now))
        {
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
            let mut pins = self.pins()?;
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
        credentials.device().tell(Method::POST, path, list).await
    }

    pub(crate) async fn verify_bundle(
        &self,
        bundle: &IdentityBundle,
        root: Option<Root>,
    ) -> Result<VerifiedIdentity> {
        let bundle = bundle.clone();
        self.check_with_pins(move |pins| {
            let anchor = root.as_ref().map_or(Anchor::Pinned, Anchor::Root);
            pins.verify(&bundle, anchor, crate::clock::now_ms())
        })
        .await
    }

    /// The devices of a person as they are now, checked against the identity that this one trusts.
    pub(crate) async fn fetch_identity(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<VerifiedIdentity> {
        credentials.check()?;
        let own = user_id == credentials.user_id;
        let mut kept = credentials.account.kept_identity(user_id);
        if !own {
            let recorded = self.recorded_root(credentials, user_id).await?;
            kept = kept.filter(|kept| recorded == Some(kept.identity.root));
        }
        let known = kept.as_ref().map(|kept| kept.tag.as_str());
        let (verified, tag) = match (credentials.changed_bundle(user_id, known).await?, kept) {
            (None, Some(kept)) => (kept.identity, kept.tag),
            (None, None) => return Err(no_identity()),
            (Some((bundle, tag)), _) => {
                let root = if own {
                    self.require_same_identity(&bundle)?;
                    None
                } else {
                    Some(self.friend_root(credentials, user_id, &bundle).await?)
                };
                (self.verify_bundle(&bundle, root).await?, tag)
            }
        };
        credentials.account.keep_identity(user_id, &verified, tag);
        self.without_blocked_devices(user_id, verified).await
    }

    fn require_same_identity(&self, own: &IdentityBundle) -> Result<()> {
        if self.pins()?.own_identity_replaced(own) {
            return Err(Error::Trust(text!(
                "You reset your trusted devices on another device. Approve this device from that device, or start fresh here."
            )));
        }
        Ok(())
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
            _ => self.fetch_identity(credentials, user_id).await,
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
            None => self.fetch_identity(credentials, user).await,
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

impl Credentials {
    /// What the server says about the devices of a person. Nothing is checked yet except whose they are.
    pub(super) async fn bundle(&self, user_id: &str) -> Result<IdentityBundle> {
        let said = self.changed_bundle(user_id, None).await?;
        said.map(|(bundle, _)| bundle).ok_or_else(no_identity)
    }

    /// The same with the server's tag, or nothing when the server still says what `known` names.
    async fn changed_bundle(
        &self,
        user_id: &str,
        known: Option<&str>,
    ) -> Result<Option<(IdentityBundle, String)>> {
        let said: Option<(IdentityBundle, String)> = if user_id == self.user_id {
            self.person().changed("api/me/identity", known).await?
        } else {
            let path = format!("api/users/{}/identity", path_segment(user_id)?);
            self.device().changed(&path, known).await?
        };
        self.check()?;
        if said
            .as_ref()
            .is_some_and(|(bundle, _)| bundle.user_id != user_id)
        {
            return Err(untrusted(
                "The server sent the trusted devices of another account.",
            ));
        }
        Ok(said)
    }
}

fn no_identity() -> Error {
    invalid("The server sent no device identity.")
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
    let issued = verified.list.successor_issued_at(crate::clock::now_ms())?;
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
        let now = crate::clock::now_ms();
        let mut devices = kept.identity.devices.values();
        (!kept.identity.list.has_ended(now)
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
