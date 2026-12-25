//! How the browsers of the Chromium family seal their cookies on macOS and Linux.

use std::path::Path;

use aes::Aes128;
use cbc::{
    Decryptor,
    cipher::{BlockModeDecrypt as _, KeyIvInit as _, block_padding::Pkcs7},
};
use sha1::Sha1;

use super::{
    CopyError,
    chromium::{Family, Opener, WITH_KEY},
};

const SALT: &[u8] = b"saltysalt";
pub(super) const IV: [u8; 16] = [b' '; 16];
pub(super) const KEY_BYTES: usize = 16;
const KEY_ROUNDS: u32 = if cfg!(target_os = "macos") { 1003 } else { 1 };
const WITH_SYSTEM_KEY: &[u8] = b"v11";

#[derive(Default)]
pub(super) struct SealKeys {
    pub(super) with_key: Option<[u8; KEY_BYTES]>,
    pub(super) with_system_key: Option<[u8; KEY_BYTES]>,
}

pub(super) fn key_of(password: &[u8]) -> [u8; KEY_BYTES] {
    pbkdf2::pbkdf2_hmac_array::<Sha1, KEY_BYTES>(password, SALT, KEY_ROUNDS)
}

fn opened(key: &[u8; KEY_BYTES], sealed: &[u8]) -> Option<Vec<u8>> {
    Decryptor::<Aes128>::new(key.into(), (&IV).into())
        .decrypt_padded_vec::<Pkcs7>(sealed)
        .ok()
}

impl Opener for SealKeys {
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        if let Some(rest) = sealed.strip_prefix(WITH_KEY) {
            return opened(self.with_key.as_ref()?, rest);
        }
        if let Some(rest) = sealed.strip_prefix(WITH_SYSTEM_KEY) {
            return opened(self.with_system_key.as_ref()?, rest);
        }
        None
    }
}

#[cfg(target_os = "macos")]
pub(super) fn opener(family: &Family, _folder: &Path) -> Result<Box<dyn Opener>, CopyError> {
    let password =
        security_framework::passwords::get_generic_password(family.secret, family.account)
            .map_err(|error| {
                tracing::info!(
                    code = error.code(),
                    browser = family.name,
                    "no key of sign-ins"
                );
                CopyError::NoAccess(family.name.to_owned())
            })?;
    Ok(Box::new(SealKeys {
        with_key: Some(key_of(&password)),
        with_system_key: None,
    }))
}

#[cfg(not(target_os = "macos"))]
fn system_password(application: &str) -> Option<Vec<u8>> {
    use secret_service::{EncryptionType, SecretService};

    let runtime = tokio::runtime::Handle::try_current().ok()?;
    runtime.block_on(async {
        let service = SecretService::connect(EncryptionType::Dh).await.ok()?;
        let found = service
            .search_items(std::collections::HashMap::from([(
                "application",
                application,
            )]))
            .await
            .ok()?;
        let item = found.unlocked.first()?;
        item.get_secret().await.ok()
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn opener(family: &Family, _folder: &Path) -> Result<Box<dyn Opener>, CopyError> {
    Ok(Box::new(SealKeys {
        with_key: Some(key_of(b"peanuts")),
        with_system_key: system_password(family.application).map(|password| key_of(&password)),
    }))
}
