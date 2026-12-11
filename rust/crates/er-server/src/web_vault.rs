//! Read and write the web vault envelope used across the Rust cutover.

use base64::Engine;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

const MODEL_KEY_ROLE: &str = "ai";

pub(crate) struct WebVault(LessSafeKey);

impl WebVault {
    pub(crate) fn from_base64(encoded: &str) -> Option<Self> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).ok()?;
        Some(Self(LessSafeKey::new(key)))
    }

    pub(crate) fn seal_service_key(
        &self,
        org: &str,
        role: &str,
        key: String,
    ) -> Option<(String, String)> {
        let mut nonce = [0; 12];
        SystemRandom::new().fill(&mut nonce).ok()?;
        let aad = format!("{org}\0{role}");
        let mut sealed = key.into_bytes();
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad.as_bytes()),
                &mut sealed,
            )
            .ok()?;
        Some((hex::encode(sealed), hex::encode(nonce)))
    }

    pub(crate) fn seal_model_key(&self, org: &str, key: String) -> Option<(String, String)> {
        self.seal_service_key(org, MODEL_KEY_ROLE, key)
    }

    pub(crate) fn model_key(&self, org: &str, ciphertext: &str, nonce: &str) -> Option<String> {
        let mut sealed = hex::decode(ciphertext).ok()?;
        let nonce = Nonce::try_assume_unique_for_key(&hex::decode(nonce).ok()?).ok()?;
        let aad = format!("{org}\0{MODEL_KEY_ROLE}");
        let plaintext = self
            .0
            .open_in_place(nonce, Aad::from(aad.as_bytes()), &mut sealed)
            .ok()?;
        let key = std::str::from_utf8(plaintext).ok()?.trim();
        if key.is_empty() {
            None
        } else {
            Some(key.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_web_vault_envelope_for_its_workspace() {
        // Produced by Node createCipheriv using the existing vault format.
        let key = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let nonce = "000102030405060708090a0b";
        let sealed = "216bae6fb097a736e02ef3eeddc41308fa10c95b59735e1925124aeb6305ad83b7";
        let vault = WebVault::from_base64(key).unwrap();
        assert_eq!(
            vault.model_key("sample", sealed, nonce).as_deref(),
            Some("fixture-model-key")
        );
        assert!(vault.model_key("other", sealed, nonce).is_none());
        assert!(vault.model_key("sample", &sealed[..40], nonce).is_none());
        assert!(vault.model_key("sample", sealed, "").is_none());
        assert!(WebVault::from_base64("AA==").is_none());
    }
}
