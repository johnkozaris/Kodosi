//! Makes a recovery key, and brings a person back in with it.

use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use super::{BackendClient, device_identity, host_label, projects};
use crate::{
    identity::{
        crypto::{self, decode},
        keys::{DeviceKeys, ProjectKeyPair},
        pins::{Pins, VerifiedIdentity},
        recovery::{self, RecoveryKey},
    },
    network::{Error, NetworkEvent, Result, http::Credentials},
};

const SAVED_PROJECT_KEY_BYTES: usize = 4096;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedProjectKey {
    device_id: String,
    project_key_box: String,
}

impl BackendClient {
    pub(super) async fn create_recovery_key(&self) -> Result<String> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let own = &credentials.user_id;
        let mut verified = self.fetch_identity(&credentials, own).await?;
        let earlier = verified
            .devices
            .keys()
            .find(|device| recovery::is_recovery_device(device))
            .cloned();
        if let Some(earlier) = earlier {
            self.revoke_device(&earlier).await?;
            verified = self.fetch_identity(&credentials, own).await?;
        }
        let text = recovery::new_text()?;
        let key = RecoveryKey::derive(&text, &credentials.user_id, &verified.root)?;
        let project_keys = ProjectKeyPair::generate()?;
        let mut body = device_identity::sign_addition(
            &verified,
            &device_identity::NewDevice {
                device_id: &key.device_id,
                label: recovery::LABEL,
                signing_public: &key.signing_public(),
            },
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
        )?;
        let proof = projects::project_key_proof(
            &credentials.user_id,
            &key.device_id,
            project_keys.public(),
        )?;
        body["projectKeyBox"] = json!(BASE64.encode(key.seal(&project_keys)?));
        body["projectKey"] = json!({
            "publicKey": BASE64.encode(project_keys.public()),
            "signature": BASE64.encode(crypto::sign(key.signing_key(), &proof)?),
        });
        credentials
            .device()
            .tell(Method::POST, "api/me/recovery-key", body)
            .await?;
        Ok(text.as_str().to_owned())
    }

    pub(super) async fn use_recovery_key(&self, typed: &str) -> Result<Vec<NetworkEvent>> {
        let mut credentials = self.credentials()?;
        if credentials.enrolled {
            return Err(Error::Text(text!("This device is already approved.")));
        }
        let (user, device) = (&credentials.user_id, &credentials.keys.device_id);
        if self.pins()?.is_revoked(user, device) {
            credentials = self.replace_local_keys(credentials).await?;
        }
        let bundle = credentials.bundle(&credentials.user_id).await?;
        let identity_root = bundle.root()?;
        let key = RecoveryKey::derive(typed, &credentials.user_id, &identity_root)?;
        let known = Pins::without_time(&bundle, &identity_root)?;
        if known
            .devices
            .get(&key.device_id)
            .is_none_or(|entry| entry.sig_public_key != key.signing_public())
        {
            return Err(Error::Trust(text!(
                "This is not the recovery key of this account."
            )));
        }
        if !known.devices.contains_key(&credentials.keys.device_id) {
            let saved: SavedProjectKey = credentials.person().get("api/me/recovery-key").await?;
            if saved.device_id != key.device_id {
                return Err(Error::Trust(text!(
                    "This is not the recovery key of this account."
                )));
            }
            let project_keys =
                key.open(&decode(&saved.project_key_box, SAVED_PROJECT_KEY_BYTES)?)?;
            credentials.keys = self
                .keep_recovery_project_key(
                    &credentials,
                    Some((key.device_id.clone(), project_keys)),
                )
                .await?;
            self.approve_with_recovery_key(&credentials, &key, &known)
                .await?;
        }
        let current = credentials.bundle(&credentials.user_id).await?;
        let verified = self.verify_bundle(&current, Some(identity_root)).await?;
        if !device_identity::device_enrolled(&verified, &credentials) {
            return Err(Error::Trust(text!(
                "The recovery key could not approve this device."
            )));
        }
        self.ensure_enrolled().await?;
        if !self.credentials()?.enrolled {
            return Err(Error::Text(text!(
                "The recovery key could not approve this device."
            )));
        }
        let mut events = self.enrollment_events().await?;
        events.push(self.session_event().await?);
        Ok(events)
    }

    pub(super) async fn keep_recovery_project_key(
        &self,
        credentials: &Credentials,
        recovery: Option<(String, ProjectKeyPair)>,
    ) -> Result<Arc<DeviceKeys>> {
        let (user, device) = (
            credentials.user_id.clone(),
            credentials.keys.device_id.clone(),
        );
        let keys = Arc::new(
            self.inner
                .secrets
                .run(credentials.account.lifetime.clone(), move |store| {
                    DeviceKeys::set_recovery(store, &user, &device, recovery)
                })
                .await?,
        );
        self.update_credentials(&credentials.account, |current| {
            if current.keys.device_id == keys.device_id {
                current.keys = Arc::clone(&keys);
            }
        })?;
        Ok(keys)
    }

    async fn approve_with_recovery_key(
        &self,
        credentials: &Credentials,
        key: &RecoveryKey,
        known: &VerifiedIdentity,
    ) -> Result<()> {
        let mut body = device_identity::sign_addition(
            known,
            &device_identity::NewDevice {
                device_id: &credentials.keys.device_id,
                label: &host_label(),
                signing_public: credentials.keys.signing_public(),
            },
            &key.device_id,
            key.signing_key(),
        )?;
        self.prove_possession(credentials, &mut body).await?;
        credentials
            .person()
            .tell(Method::POST, "api/me/devices/recover", body)
            .await
    }
}
