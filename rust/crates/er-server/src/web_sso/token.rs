//! Validate Google's signed OpenID Connect identity from the code exchange.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode,
    jwk::{AlgorithmParameters, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Failure, Verified};

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    aud: Audience,
    azp: Option<String>,
    nonce: String,
    iat: i64,
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    name: Option<String>,
    hd: Option<String>,
    at_hash: Option<String>,
}

pub(super) fn signing_key(keys: &JwkSet, kid: &str) -> Option<DecodingKey> {
    let key = keys.find(kid)?;
    if !matches!(key.algorithm, AlgorithmParameters::RSA(_))
        || key
            .common
            .key_algorithm
            .is_some_and(|alg| alg != KeyAlgorithm::RS256)
        || key
            .common
            .public_key_use
            .as_ref()
            .is_some_and(|usage| *usage != PublicKeyUse::Signature)
        || key
            .common
            .key_operations
            .as_ref()
            .is_some_and(|ops| !ops.contains(&KeyOperations::Verify))
    {
        return None;
    }
    DecodingKey::from_jwk(key).ok()
}

pub(super) fn verify(
    token: &str,
    key: &DecodingKey,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    access: &str,
) -> Result<Verified, Failure> {
    let mut validation = Validation::new(Algorithm::RS256);
    validation.leeway = 30;
    validation.validate_nbf = true;
    validation.set_audience(&[client_id]);
    validation.set_issuer(&[issuer]);
    validation.set_required_spec_claims(&["exp", "aud", "iss", "sub"]);
    let claims = decode::<Claims>(token, key, &validation)
        .map_err(|_| Failure::TokenInvalid)?
        .claims;
    // This application registers one OAuth client. Only that client may be
    // the authorized party of a token with multiple audiences (OIDC §3.1.3.7).
    let audience_valid = match &claims.aud {
        Audience::One(aud) => aud == client_id,
        Audience::Many(aud) => {
            aud.iter().any(|v| v == client_id)
                && (aud.len() == 1 || claims.azp.as_deref() == Some(client_id))
        }
    };
    if !audience_valid
        || claims.azp.as_deref().is_some_and(|azp| azp != client_id)
        || claims.nonce != nonce
        || claims.iat > Utc::now().timestamp() + 30
        || claims.at_hash.is_some_and(|hash| {
            let digest = Sha256::digest(access.as_bytes());
            hash != URL_SAFE_NO_PAD.encode(&digest[..16])
        })
    {
        return Err(Failure::TokenInvalid);
    }
    let email = claims
        .email
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if email.is_empty() || claims.sub.is_empty() {
        return Err(Failure::ClaimsMissing);
    }
    if claims.email_verified != Some(true) {
        return Err(Failure::Unverified);
    }
    Ok(Verified {
        provider: "google",
        subject: claims.sub,
        email,
        name: claims
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        hd: claims
            .hd
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase()),
    })
}
