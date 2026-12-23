//! The devices of an account, and how this one becomes one of them.

use serde::Deserialize;

use super::*;
use crate::{
    identity::{ML_DSA_65_PUBLIC_KEY_LEN, pins::decode},
    protocol::{DeviceEntry, DeviceLinkRequest, DeviceReset},
};

mod linking;

#[cfg(test)]
pub(super) use linking::{LinkRequest, request_with_secret};
pub(super) use linking::{PendingLink, PendingOffer, offer_resolved};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingReset {
    request_id: String,
    device_id: String,
    device_label: String,
    ready_at_ms: i64,
    ready: bool,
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
                Ok(verified) => verified
                    .devices
                    .values()
                    .map(|certificate| DeviceEntry {
                        device_id: certificate.device_id.clone(),
                        label: certificate.device_label.clone(),
                        cert_issued_at_ms: certificate.issued_at_ms.cast_signed(),
                        recovery_key: identity::recovery::is_recovery_device(
                            &certificate.device_id,
                        ),
                    })
                    .collect(),
                Err(
                    Error::Invalid { .. } | Error::Trust(_) | Error::Backend { status: 404, .. },
                ) if !credentials.enrolled => Vec::new(),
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
        let reset = self.pending_reset(&credentials).await?;
        let list = EventBody::DevicesList {
            self_device_id: credentials.keys.device_id.clone(),
            local_device_enrolled: credentials.enrolled,
            notice: credentials.notice.clone(),
            devices,
            reset: reset.map(|reset| DeviceReset {
                reset_id: reset.request_id,
                device_label: reset.device_label,
                this_device: reset.device_id == credentials.keys.device_id,
                ready_at_ms: reset.ready_at_ms,
            }),
        };
        let mut result = vec![list.into()];
        if credentials.enrolled {
            let requests = self
                .link_requests(&credentials)
                .await?
                .into_iter()
                .map(|request| DeviceLinkRequest {
                    request_id: request.request_id.to_string(),
                    device_label: request.device_label,
                })
                .collect();
            result.push(EventBody::DeviceLinksSnapshot { requests }.into());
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
