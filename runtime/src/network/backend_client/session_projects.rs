use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{BackendClient, Credentials, Result, SessionDto, crypto};
#[cfg(feature = "host")]
use crate::identity::{ML_DSA_65_SIGNATURE_LEN, pins::decode};

impl BackendClient {
    /// The signed choice of the project that a session goes into, or of none.
    pub(super) async fn project_choice(
        &self,
        credentials: &Credentials,
        current: &SessionDto,
        project: Option<Uuid>,
    ) -> Result<Value> {
        let history = match project {
            Some(project) => {
                self.refresh_project_keys(credentials, project, None)
                    .await?;
                self.project_history(credentials, project).await?
            }
            None => String::new(),
        };
        let sequence = (current.project_sequence + 1).max(crate::identity::now_ms());
        let device = &credentials.keys.device_id;
        let preimage = crypto::terminal_project_preimage(
            &current.owner_user_id,
            current.id,
            current.incarnation_id,
            project,
            &history,
            sequence,
            device,
        )?;
        let signature = crypto::sign(credentials.keys.signing_key(), &preimage)?;
        Ok(
            json!({"deviceId":device,"sequence":sequence,"signature":BASE64.encode(signature),"history":history}),
        )
    }

    #[cfg(feature = "host")]
    pub(crate) async fn project_change(
        &self,
        credentials: &Credentials,
        local: (Option<Uuid>, u64),
        dto: &SessionDto,
    ) -> Option<(Option<Uuid>, u64)> {
        let signed = dto.project_sequence > local.1 && self.signed_by_owner(credentials, dto).await;
        let change = project_change(local, dto, signed);
        if change.is_none() && dto.project_id != local.0 {
            tracing::warn!(session = %dto.id, "the server named a project that no device of the owner signed; the session stays out of it");
        }
        change
    }

    #[cfg(feature = "host")]
    async fn signed_by_owner(&self, credentials: &Credentials, dto: &SessionDto) -> bool {
        let Some(choice) = &dto.project_choice else {
            return false;
        };
        if dto.owner_user_id != credentials.user_id {
            return false;
        }
        let key = self
            .device_key(credentials, None, &credentials.user_id, &choice.device_id)
            .await;
        if !key.is_ok_and(|key| key.is_some_and(|public| signature_holds(dto, &public))) {
            return false;
        }
        match dto.project_id {
            Some(project) => self
                .project_holds(credentials, project, &choice.history)
                .await
                .unwrap_or(false),
            None => choice.history.is_empty(),
        }
    }
}

#[cfg(feature = "host")]
fn project_change(
    (project, sequence): (Option<Uuid>, u64),
    dto: &SessionDto,
    signed: bool,
) -> Option<(Option<Uuid>, u64)> {
    let newest = if signed {
        dto.project_sequence
    } else {
        sequence
    };
    if dto.project_id == project {
        return signed.then_some((project, newest));
    }
    (dto.project_id.is_none() || signed).then_some((dto.project_id, newest))
}

#[cfg(feature = "host")]
fn signature_holds(dto: &SessionDto, public: &[u8]) -> bool {
    let Some(choice) = &dto.project_choice else {
        return false;
    };
    let Ok(preimage) = crypto::terminal_project_preimage(
        &dto.owner_user_id,
        dto.id,
        dto.incarnation_id,
        dto.project_id,
        &choice.history,
        dto.project_sequence,
        &choice.device_id,
    ) else {
        return false;
    };
    decode(&choice.signature, ML_DSA_65_SIGNATURE_LEN)
        .is_ok_and(|signature| crypto::verify(public, &preimage, &signature))
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;
    use crate::{
        identity::keys::DeviceKeys,
        network::{fake_backend::listed, wire::ProjectChoice},
    };

    fn dto(project: Option<Uuid>, sequence: u64) -> SessionDto {
        let mut dto: SessionDto =
            serde_json::from_value(listed("owner", "host", project, &[])).unwrap();
        dto.project_sequence = sequence;
        dto
    }

    fn signed(keys: &DeviceKeys, mut dto: SessionDto) -> SessionDto {
        let history = "a".repeat(64);
        let preimage = crypto::terminal_project_preimage(
            &dto.owner_user_id,
            dto.id,
            dto.incarnation_id,
            dto.project_id,
            &history,
            dto.project_sequence,
            &keys.device_id,
        )
        .unwrap();
        dto.project_choice = Some(ProjectChoice {
            device_id: keys.device_id.clone(),
            signature: BASE64.encode(crypto::sign(keys.signing_key(), &preimage).unwrap()),
            history,
        });
        dto
    }

    #[test]
    fn a_host_takes_a_project_only_with_a_newer_signed_choice_and_leaves_one_without() {
        let project = Some(Uuid::now_v7());
        let (claimed, left) = (dto(project, 7), dto(None, 9));
        for (kept, dto, signed, change) in [
            ((None, 0), &claimed, false, None),
            ((None, 0), &claimed, true, Some((project, 7))),
            ((project, 3), &claimed, false, None),
            ((project, 3), &claimed, true, Some((project, 7))),
            ((project, 5), &left, false, Some((None, 5))),
            ((project, 5), &left, true, Some((None, 9))),
            ((None, 5), &left, false, None),
        ] {
            assert_eq!(project_change(kept, dto, signed), change);
        }
    }

    #[test]
    fn a_signature_holds_only_for_its_own_session_project_and_sequence() {
        let keys = DeviceKeys::generate().unwrap();
        let choice = signed(&keys, dto(Some(Uuid::now_v7()), 11));
        assert!(signature_holds(&choice, keys.signing_public()));
        let other = DeviceKeys::generate().unwrap();
        assert!(!signature_holds(&choice, other.signing_public()));
        let changes: [fn(&mut SessionDto); 4] = [
            |moved| moved.project_id = Some(Uuid::now_v7()),
            |replayed| replayed.project_sequence = 12,
            |forked| forked.project_choice.as_mut().unwrap().history = "b".repeat(64),
            |elsewhere| elsewhere.incarnation_id = Uuid::now_v7(),
        ];
        for change in changes {
            let mut changed = choice.clone();
            change(&mut changed);
            assert!(!signature_holds(&changed, keys.signing_public()));
        }
    }
}
