//! The bytes that a device signs to prove something to the server, each kind under its own name.

use aws_lc_rs::signature::PqdsaKeyPair;
use uuid::Uuid;

use super::{Result, invalid};
use crate::identity::crypto::{sign, signed_fields};

pub(super) fn sign_challenge(key: &PqdsaKeyPair, challenge: &[u8]) -> Result<Vec<u8>> {
    if challenge.len() != 32 {
        return Err(invalid("Device challenge must be 32 bytes."));
    }
    let mut bytes = b"kodosi-device-pop-v1".to_vec();
    bytes.extend_from_slice(challenge);
    sign(key, &bytes)
}

pub(super) fn device_session(
    user_id: &str,
    device_id: &str,
    challenge_id: &Uuid,
    challenge: &[u8],
) -> Result<Vec<u8>> {
    if user_id.is_empty() || device_id.is_empty() || challenge_id.is_nil() || challenge.len() != 32
    {
        return Err(invalid("Device session proof is incomplete."));
    }
    let id = challenge_id.to_string();
    let mut bytes = signed_fields(
        b"kodosi-device-session-v1",
        &[user_id.as_bytes(), device_id.as_bytes(), id.as_bytes()],
    )?;
    bytes.extend_from_slice(challenge);
    Ok(bytes)
}

pub(super) fn terminal_project(
    owner_id: &str,
    terminal: Uuid,
    incarnation: Uuid,
    project: Option<Uuid>,
    history: &str,
    sequence: u64,
    device_id: &str,
) -> Result<Vec<u8>> {
    let project = project.map_or_default(|project| project.to_string());
    signed_fields(
        b"kodosi-terminal-room-v2",
        &[
            owner_id.as_bytes(),
            terminal.to_string().as_bytes(),
            incarnation.to_string().as_bytes(),
            project.as_bytes(),
            history.as_bytes(),
            &sequence.to_be_bytes(),
            device_id.as_bytes(),
        ],
    )
}

pub(super) fn terminal_close(
    owner_id: &str,
    terminal: Uuid,
    incarnation: Uuid,
    user_id: &str,
    device_id: &str,
) -> Result<Vec<u8>> {
    signed_fields(
        b"kodosi-terminal-close-v1",
        &[
            owner_id.as_bytes(),
            terminal.to_string().as_bytes(),
            incarnation.to_string().as_bytes(),
            user_id.as_bytes(),
            device_id.as_bytes(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex::from_hex;
    use aws_lc_rs::signature::{
        KeyPair as _, ML_DSA_65, ML_DSA_65_SIGNING, VerificationAlgorithm as _,
    };

    #[test]
    fn the_proof_of_a_device_key_signs_the_challenge_of_the_server_under_its_own_name() {
        let pair = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let proof = sign_challenge(&pair, &[7; 32]).unwrap();
        let signed = |challenge: &[u8]| [b"kodosi-device-pop-v1".as_slice(), challenge].concat();
        let public = pair.public_key();
        ML_DSA_65
            .verify_sig(public.as_ref(), &signed(&[7; 32]), &proof)
            .unwrap();
        assert!(
            ML_DSA_65
                .verify_sig(public.as_ref(), &signed(&[8; 32]), &proof)
                .is_err()
        );
        assert!(sign_challenge(&pair, &[7; 31]).is_err());
    }

    #[test]
    fn what_a_device_signs_has_the_bytes_of_the_shared_vectors() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../protocol/crypto-domains.json");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let vectors = &manifest["deviceProofPreimageVectors"];
        let text = |name: &str, key: &str| vectors[name][key].as_str().unwrap().to_owned();
        let id = |name: &str, key: &str| Uuid::parse_str(&text(name, key)).unwrap();
        let (session, project, close) = ("sessionV1", "terminalProjectV2", "terminalCloseV1");
        let signed = [
            device_session(
                &text(session, "userId"),
                &text(session, "deviceId"),
                &id(session, "challengeId"),
                &from_hex(&text(session, "challengeHex")).unwrap(),
            ),
            terminal_project(
                &text(project, "ownerId"),
                id(project, "terminalId"),
                id(project, "incarnationId"),
                Some(id(project, "projectId")),
                &text(project, "history"),
                vectors[project]["sequence"].as_u64().unwrap(),
                &text(project, "deviceId"),
            ),
            terminal_close(
                &text(close, "ownerId"),
                id(close, "terminalId"),
                id(close, "incarnationId"),
                &text(close, "userId"),
                &text(close, "deviceId"),
            ),
        ];
        for (name, signed) in [session, project, close].into_iter().zip(signed) {
            let expected = from_hex(&text(name, "preimageHex")).unwrap();
            assert_eq!(signed.unwrap(), expected, "{name}");
        }
    }
}
