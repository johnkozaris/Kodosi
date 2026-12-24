//! The devices of an account, and how this one becomes one of them.

use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{BackendClient, device_identity, host_label, path_segment};
use crate::{
    EventBody,
    identity::{
        self, device_cert::DeviceCertificate, keys::DeviceKeys, recovery::is_recovery_device,
    },
    names,
    network::{AccountNews, Error, NetworkEvent, Result, http::Credentials},
    protocol::{DeviceEntry, DeviceLinkRequest, DeviceReset},
    text::Text,
};

mod linking;

pub(crate) use linking::LINK_LIFE;
pub(super) use linking::LinkRequest;
#[cfg(test)]
pub(super) use linking::request_with_secret;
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

/// Gives each device a name of its own. One that waits for an approval has it already.
fn tell_apart(devices: &mut [DeviceEntry], waiting: &mut [LinkRequest]) {
    let devices = devices.iter_mut().filter(|device| !device.recovery_key);
    let devices = devices.map(|device| (device.device_id.as_str(), &mut device.label));
    let waiting = waiting.iter_mut();
    let waiting = waiting.map(|request| (request.device_id.as_str(), &mut request.device_label));
    names::tell_apart(devices.chain(waiting));
}

/// What goes with a device. A lost one can hold the recovery key too, when there is one.
fn removal(recovery_key: bool, recoverable: bool) -> Text {
    match (recovery_key, recoverable) {
        (true, _) => text!("The recovery key stops working. You can make a new one."),
        (false, true) => text!(
            "It loses access until you approve it again. Kodosi does not undo what it already did. \
             If it was lost or stolen, also make a new recovery key."
        ),
        (false, false) => text!(
            "It loses access until you approve it again. Kodosi does not undo what it already did."
        ),
    }
}

impl BackendClient {
    pub(super) async fn enrollment_events(&self) -> Result<Vec<NetworkEvent>> {
        let mut events = vec![AccountNews::Changed.into()];
        events.extend(self.device_events().await?);
        Ok(events)
    }

    pub(super) async fn device_events(&self) -> Result<Vec<NetworkEvent>> {
        let credentials = self.credentials()?;
        self.settle_offer(&credentials).await;
        let own = &credentials.keys.device_id;
        let mut devices = if self.pins()?.contains(&credentials.user_id) {
            match self.trusted_devices(&credentials).await {
                Ok(devices) => devices,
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
        let mut waiting = if credentials.enrolled {
            self.link_requests(&credentials).await?
        } else {
            Vec::new()
        };
        tell_apart(&mut devices, &mut waiting);
        // This device first, then the others by name, and the recovery key at the end.
        devices.sort_by(|left, right| {
            let place = |device: &DeviceEntry| (device.recovery_key, device.device_id != *own);
            place(left)
                .cmp(&place(right))
                .then_with(|| names::in_order(&left.label, &right.label))
                .then_with(|| left.device_id.cmp(&right.device_id))
        });
        let here = reset.as_ref().is_some_and(|reset| reset.device_id == *own);
        let reset = reset.map(|reset| DeviceReset {
            reset_id: reset.request_id,
            device_label: reset.device_label,
            ready_at_ms: reset.ready_at_ms,
            ready: reset.ready,
        });
        let (own, others) = if here { (reset, None) } else { (None, reset) };
        let mut result = vec![
            AccountNews::Reset(own).into(),
            EventBody::DevicesList {
                devices,
                reset: others,
            }
            .into(),
        ];
        if credentials.enrolled {
            let requests = waiting.into_iter().map(|request| DeviceLinkRequest {
                request_id: request.request_id.to_string(),
                device_label: request.device_label,
            });
            let requests = requests.collect();
            result.push(EventBody::DeviceLinksSnapshot { requests }.into());
        }
        Ok(result)
    }

    async fn trusted_devices(&self, credentials: &Credentials) -> Result<Vec<DeviceEntry>> {
        let own = self.fetch_identity(credentials, &credentials.user_id);
        let certificates = own.await?.devices;
        let is_key = |certificate: &DeviceCertificate| is_recovery_device(&certificate.device_id);
        let recoverable = certificates.values().any(is_key);
        let entry = |certificate: &DeviceCertificate| DeviceEntry {
            device_id: certificate.device_id.clone(),
            label: certificate.device_label.clone(),
            cert_issued_at_ms: certificate.issued_at_ms.cast_signed(),
            recovery_key: is_key(certificate),
            removal: removal(is_key(certificate), recoverable),
        };
        Ok(certificates.values().map(entry).collect())
    }

    pub(super) async fn device_events_after_change(&self) -> Vec<NetworkEvent> {
        self.device_events().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the devices were not read after a change; the next notice of a change reads them");
            Vec::new()
        })
    }

    async fn reapproval_credentials(&self) -> Result<Credentials> {
        let credentials = self.credentials()?;
        if credentials.enrolled || !self.pins()?.contains(&credentials.user_id) {
            return Ok(credentials);
        }
        match self
            .fetch_identity(&credentials, &credentials.user_id)
            .await
        {
            Err(Error::Invalid { .. } | Error::Trust(_) | Error::Backend { status: 404, .. }) => {
                return Err(Error::Text(text!(
                    "No device of this account can approve this device now. Start fresh on this device."
                )));
            }
            result => result?,
        };
        let (user, device) = (&credentials.user_id, &credentials.keys.device_id);
        if !self.pins()?.is_revoked(user, device) {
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
        self.pins()?.forget(&credentials.user_id)?;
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
        let path = format!("api/me/identity/reset/{}", path_segment(reset)?);
        let credentials = self.credentials()?;
        let person = credentials.person();
        person.tell(Method::DELETE, &path, Value::Null).await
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
        let own = &credentials.user_id;
        let verified = self.fetch_identity(&credentials, own).await?;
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
        self.block_device(own, id).await?;
        #[cfg(feature = "host")]
        credentials.account.review_access();
        self.send_list(&credentials, list).await?;
        self.fetch_identity(&credentials, own).await?;
        #[cfg(feature = "host")]
        credentials.account.review_access();
        Ok(())
    }
}
