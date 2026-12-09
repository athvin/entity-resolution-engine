//! The browser may carry an in-flight attempt across an upgrade or rollback.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::Rng;
use ring::{aead, hkdf};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub(super) struct CookieKey {
    purpose: &'static str,
    key: aead::LessSafeKey,
}

#[derive(Deserialize, Serialize)]
struct Envelope<T> {
    payload: T,
    exp: i64,
}

impl CookieKey {
    pub(super) fn new(secret: &str, purpose: &'static str) -> Self {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(secret.as_bytes());
        let info = [b"er-sealed-cookie:".as_slice(), purpose.as_bytes()];
        let key = prk
            .expand(&info, &aead::AES_256_GCM)
            .expect("AES-256 is within HKDF's output limit");
        Self {
            purpose,
            key: aead::LessSafeKey::new(key.into()),
        }
    }

    pub(super) fn seal<T: Serialize>(&self, payload: &T, expires_ms: i64) -> Option<String> {
        let mut iv = [0u8; 12];
        rand::rng().fill_bytes(&mut iv);
        let mut body = serde_json::to_vec(&Envelope {
            payload,
            exp: expires_ms,
        })
        .ok()?;
        let tag = self
            .key
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(iv),
                aead::Aad::from(self.purpose.as_bytes()),
                &mut body,
            )
            .ok()?;
        Some(format!(
            "{}.{}.{}",
            URL_SAFE_NO_PAD.encode(iv),
            URL_SAFE_NO_PAD.encode(body),
            URL_SAFE_NO_PAD.encode(tag)
        ))
    }

    pub(super) fn open<T: DeserializeOwned>(&self, encoded: &str, now_ms: i64) -> Option<T> {
        let mut parts = encoded.split('.');
        let iv = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
        let mut body = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
        let tag = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
        if parts.next().is_some() || tag.len() != aead::AES_256_GCM.tag_len() {
            return None;
        }
        body.extend_from_slice(&tag);
        let plain = self
            .key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(&iv).ok()?,
                aead::Aad::from(self.purpose.as_bytes()),
                &mut body,
            )
            .ok()?;
        let envelope: Envelope<T> = serde_json::from_slice(plain).ok()?;
        (envelope.exp > now_ms).then_some(envelope.payload)
    }
}
