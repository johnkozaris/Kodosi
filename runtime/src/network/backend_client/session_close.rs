//! The signed request to close a session whose computer is away. That computer checks it when it is
//! back.

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
#[cfg(feature = "host")]
use reqwest::Method;
use serde_json::{Value, json};

use super::{BackendClient, Credentials, Result, SessionDto};
#[cfg(feature = "host")]
use crate::network::Earlier;
use crate::{identity::crypto, network::proofs};

impl BackendClient {
    pub(super) fn close_request(credentials: &Credentials, current: &SessionDto) -> Result<Value> {
        let device = &credentials.keys.device_id;
        let preimage = proofs::terminal_close(
            &current.owner_user_id,
            current.id,
            current.incarnation_id,
            &credentials.user_id,
            device,
        )?;
        let signature = crypto::sign(credentials.keys.signing_key(), &preimage)?;
        Ok(
            json!({"incarnationId":current.incarnation_id,"deviceId":device,"signature":BASE64.encode(signature)}),
        )
    }

    #[cfg(feature = "host")]
    pub(crate) async fn refuse_close(
        &self,
        credentials: &Credentials,
        dto: &SessionDto,
    ) -> Result<()> {
        let path = format!(
            "api/sessions/{}/close-request?incarnationId={}",
            dto.id, dto.incarnation_id
        );
        credentials
            .device()
            .tell(Method::DELETE, &path, Value::Null)
            .await
    }
}

/// The request can be from before this computer started again. Then it names the session that this one
/// goes on from.
#[cfg(feature = "host")]
pub(crate) fn close_signature_holds(
    dto: &SessionDto,
    earlier: Option<Earlier>,
    public: &[u8],
) -> bool {
    let Some(request) = &dto.close_request else {
        return false;
    };
    let own = Earlier {
        id: dto.id,
        run: dto.incarnation_id,
    };
    std::iter::once(own).chain(earlier).any(|session| {
        proofs::terminal_close(
            &dto.owner_user_id,
            session.id,
            session.run,
            &request.user_id,
            &request.device_id,
        )
        .is_ok_and(|preimage| crypto::signed_by(public, &preimage, &request.signature))
    })
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{
        identity::keys::DeviceKeys,
        network::{fake_backend::listed, wire::CloseRequest},
    };

    fn asked(keys: &DeviceKeys, user: &str) -> SessionDto {
        let mut dto: SessionDto =
            serde_json::from_value(listed("owner", "host", None, &[])).unwrap();
        let preimage = proofs::terminal_close(
            &dto.owner_user_id,
            dto.id,
            dto.incarnation_id,
            user,
            &keys.device_id,
        )
        .unwrap();
        dto.close_request = Some(CloseRequest {
            user_id: user.to_owned(),
            device_id: keys.device_id.clone(),
            signature: BASE64.encode(crypto::sign(keys.signing_key(), &preimage).unwrap()),
        });
        dto
    }

    #[test]
    fn a_close_request_holds_only_for_its_own_session_person_and_device() {
        let keys = DeviceKeys::generate().unwrap();
        let request = asked(&keys, "friend");
        assert!(close_signature_holds(&request, None, keys.signing_public()));
        let other = DeviceKeys::generate().unwrap();
        assert!(!close_signature_holds(
            &request,
            None,
            other.signing_public()
        ));
        let changes: [fn(&mut SessionDto); 3] = [
            |elsewhere| elsewhere.incarnation_id = Uuid::now_v7(),
            |someone| someone.close_request.as_mut().unwrap().user_id = "owner".to_owned(),
            |unasked| unasked.close_request = None,
        ];
        for change in changes {
            let mut changed = request.clone();
            change(&mut changed);
            assert!(!close_signature_holds(
                &changed,
                None,
                keys.signing_public()
            ));
        }
        let mut back = request.clone();
        (back.id, back.incarnation_id) = (Uuid::now_v7(), Uuid::now_v7());
        let holds = |id, run| {
            let earlier = Some(Earlier { id, run });
            close_signature_holds(&back, earlier, keys.signing_public())
        };
        assert!(holds(request.id, request.incarnation_id));
        assert!(!holds(request.id, Uuid::now_v7()));
        assert!(!holds(Uuid::now_v7(), request.incarnation_id));
    }
}
