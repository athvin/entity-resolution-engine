//! Verify a previously completed provider callback while the person signs up.
use axum::http::StatusCode;
use chrono::Utc;
use serde::{Deserialize, Serialize};

use super::{cookie::CookieKey, flag_on};
use crate::{AppState, pg, web_session::Refusal};

pub(crate) struct PendingSignIn {
    pub(crate) can_found: bool,
    key: CookieKey,
}

impl PendingSignIn {
    pub(super) fn new(secret: &str, can_found: bool) -> Self {
        Self {
            can_found,
            key: CookieKey::new(secret, "pending-identity"),
        }
    }

    pub(crate) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let secret = get("ERWEB_SESSION_SECRET").filter(|s| s.encode_utf16().count() >= 32)?;
        Some(Self::new(
            &secret,
            flag_on(get("ERWEB_SELF_SERVE_SIGNUP_ENABLED")),
        ))
    }

    pub(super) fn seal(&self, payload: &PendingIdentity) -> Option<String> {
        self.key
            .seal(payload, Utc::now().timestamp_millis() + 900_000)
    }
}

#[derive(Deserialize, Serialize)]
pub(crate) struct PendingIdentity {
    #[serde(default = "google")]
    pub(crate) provider: String,
    pub(crate) sub: String,
    pub(crate) email: String,
    pub(crate) name: Option<String>,
    pub(crate) hd: Option<String>,
    pub(crate) invite: Option<String>,
}

fn google() -> String {
    "google".into()
}

impl PendingIdentity {
    pub(crate) fn read(state: &AppState, encoded: Option<&str>) -> Result<Self, Refusal> {
        state
            .pending_signin
            .as_ref()
            .zip(encoded)
            .and_then(|(settings, cookie)| {
                settings
                    .key
                    .open::<Self>(cookie, Utc::now().timestamp_millis())
            })
            .filter(|identity| {
                identity.provider == "google"
                    && !identity.sub.is_empty()
                    && identity.email.len() >= 3
            })
            .ok_or_else(|| {
                Refusal(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "that sign-in expired — continue with Google again".into(),
                )
            })
    }

    pub(crate) fn invite_hash(&self) -> Option<String> {
        self.invite.as_deref().map(pg::hash_secret)
    }
}
