//! Seals, opens and signs what goes over the server, which must not read or change it.

use aws_lc_rs::{
    aead, rand,
    signature::{ML_DSA_65, PqdsaKeyPair, VerificationAlgorithm as _},
};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{Result, invalid};
use crate::identity::{LpWriter, ML_DSA_65_SIGNATURE_LEN, pins::decode};

pub(crate) fn signed_fields(domain: &[u8], fields: &[&[u8]]) -> Result<Vec<u8>> {
    let mut writer = LpWriter::new("signed field");
    for field in fields {
        writer.write_lp_bytes(field)?;
    }
    Ok([domain, &writer.finish()].concat())
}

pub(crate) const NONCE_BYTES: usize = 12;

fn sealing_key(key: &[u8]) -> Option<aead::LessSafeKey> {
    Some(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, key).ok()?,
    ))
}

pub(crate) fn seal(
    key: &[u8],
    context: &[u8],
    plain: &[u8],
) -> Option<([u8; NONCE_BYTES], Vec<u8>)> {
    let mut nonce = [0; NONCE_BYTES];
    rand::fill(&mut nonce).ok()?;
    let mut ciphertext = Vec::new();
    sealing_key(key)?
        .seal_out_of_place_append(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(context),
            plain,
            &[],
            &mut ciphertext,
        )
        .ok()?;
    Some((nonce, ciphertext))
}

pub(crate) fn open(
    key: &[u8],
    context: &[u8],
    nonce: &[u8],
    ciphertext: Vec<u8>,
) -> Option<Zeroizing<Vec<u8>>> {
    let nonce: [u8; NONCE_BYTES] = nonce.try_into().ok()?;
    let mut bytes = Zeroizing::new(ciphertext);
    let len = sealing_key(key)?
        .open_in_place(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(context),
            bytes.as_mut(),
        )
        .ok()?
        .len();
    bytes.truncate(len);
    Some(bytes)
}

pub(crate) fn sign(key: &PqdsaKeyPair, preimage: &[u8]) -> Result<Vec<u8>> {
    let mut signature = vec![0; ML_DSA_65_SIGNATURE_LEN];
    let len = key
        .sign(preimage, &mut signature)
        .map_err(|_| invalid("Device signature failed."))?;
    signature.truncate(len);
    Ok(signature)
}

pub(crate) fn verify(public: &[u8], preimage: &[u8], signature: &[u8]) -> bool {
    ML_DSA_65.verify_sig(public, preimage, signature).is_ok()
}

/// Whether the device with this key made a signature that came as text.
pub(crate) fn signed_by(public: &[u8], preimage: &[u8], signature: &str) -> bool {
    decode(signature, ML_DSA_65_SIGNATURE_LEN)
        .is_ok_and(|signature| verify(public, preimage, &signature))
}

pub(crate) fn sign_pop_challenge(key: &PqdsaKeyPair, challenge: &[u8]) -> Result<Vec<u8>> {
    if challenge.len() != 32 {
        return Err(invalid("Device challenge must be 32 bytes."));
    }
    let mut bytes = b"kodosi-device-pop-v1".to_vec();
    bytes.extend_from_slice(challenge);
    sign(key, &bytes)
}

pub(crate) fn device_session_proof_preimage(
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

pub(crate) fn terminal_project_preimage(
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

pub(crate) fn terminal_close_preimage(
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
    use aws_lc_rs::signature::{KeyPair as _, ML_DSA_65_SIGNING};

    #[test]
    fn sealing_authenticates_the_context_and_appends_one_tag_even_for_empty_data() {
        let key = [5; 32];
        for plain in [b"".as_slice(), b"private bytes"] {
            let (nonce, mut sealed) = seal(&key, b"record", plain).unwrap();
            assert_eq!(sealed.len(), plain.len() + aead::AES_256_GCM.tag_len());
            assert!(open(&key, b"other", &nonce, sealed.clone()).is_none());
            assert_eq!(
                open(&key, b"record", &nonce, sealed.clone())
                    .unwrap()
                    .as_slice(),
                plain
            );
            *sealed.last_mut().unwrap() ^= 1;
            assert!(open(&key, b"record", &nonce, sealed).is_none());
        }
    }

    #[test]
    fn the_proof_of_a_device_key_signs_the_challenge_of_the_server_under_its_own_name() {
        let pair = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).unwrap();
        let proof = sign_pop_challenge(&pair, &[7; 32]).unwrap();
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
        assert!(sign_pop_challenge(&pair, &[7; 31]).is_err());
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
            device_session_proof_preimage(
                &text(session, "userId"),
                &text(session, "deviceId"),
                &id(session, "challengeId"),
                &from_hex(&text(session, "challengeHex")).unwrap(),
            ),
            terminal_project_preimage(
                &text(project, "ownerId"),
                id(project, "terminalId"),
                id(project, "incarnationId"),
                Some(id(project, "projectId")),
                &text(project, "history"),
                vectors[project]["sequence"].as_u64().unwrap(),
                &text(project, "deviceId"),
            ),
            terminal_close_preimage(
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
