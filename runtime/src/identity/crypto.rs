//! Seals, opens and signs what goes over the server, which must not read or change it.

use aws_lc_rs::{
    aead, rand,
    signature::{ML_DSA_65, PqdsaKeyPair, VerificationAlgorithm as _},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use zeroize::Zeroizing;

use super::wire_codec::{LpWriter, ML_DSA_65_SIGNATURE_LEN};
use crate::error::network::{Result, invalid};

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

/// Bytes that came as text.
pub(crate) fn decode(value: &str, limit: usize) -> Result<Vec<u8>> {
    if value.len() > limit.div_ceil(3).saturating_mul(4) {
        return Err(invalid("Encoded data exceeds its limit."));
    }
    let bytes = BASE64
        .decode(value)
        .map_err(|_| invalid("Data is not base64."))?;
    if bytes.len() > limit {
        return Err(invalid("Decoded data exceeds its limit."));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
