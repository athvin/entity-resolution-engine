//! Provider sign-in for the web account service.
mod cookie;
mod protocol;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::Utc;
use oidc_http::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    web_session::{self, Refusal},
};
use cookie::CookieKey;
use protocol::Protocol;

pub(super) struct Google {
    origin: Url,
    protocol: Protocol,
    attempt_key: CookieKey,
}

fn https_or_loopback(url: &Url) -> bool {
    url.scheme() == "https"
        || (url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1")))
}

impl Google {
    pub(super) fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let flag = get("ERWEB_GOOGLE_SSO_ENABLED")?;
        if flag != "1" && !flag.trim().eq_ignore_ascii_case("true") {
            return None;
        }
        let required = |key| {
            get(key)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let origin = Url::parse(&required("ERWEB_PUBLIC_BASE_URL")?).ok()?;
        if !https_or_loopback(&origin)
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
        {
            return None;
        }
        let secret = get("ERWEB_SESSION_SECRET").filter(|s| s.encode_utf16().count() >= 32)?;
        let redirect = origin
            .join("api/auth/sso/google/callback")
            .ok()?
            .to_string();
        Some(Self {
            origin,
            attempt_key: CookieKey::new(&secret, "sso-google"),
            protocol: Protocol::new(
                required("ERWEB_OIDC_GOOGLE_CLIENT_ID")?,
                required("ERWEB_OIDC_GOOGLE_CLIENT_SECRET")?,
                redirect,
                get("ERWEB_OIDC_GOOGLE_ISSUER")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "https://accounts.google.com".into()),
            ),
        })
    }
}

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/internal/web/sso/providers", get(providers))
        .route("/internal/web/sso/google/start", post(start))
        .route("/internal/web/sso/google/verify", post(verify))
}

async fn providers(State(state): State<AppState>) -> Json<Value> {
    Json(if state.google_sso.is_some() {
        json!([{"id":"google","label":"Google"}])
    } else {
        json!([])
    })
}

fn configured(state: &AppState) -> Result<&Google, Refusal> {
    state
        .google_sso
        .as_deref()
        .ok_or_else(|| Refusal(StatusCode::NOT_FOUND, "not_found", "not found".into()))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Purpose {
    Login,
    Link,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Intent {
    intent: Purpose,
    next: Option<String>,
    invite: Option<String>,
    link_user_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Attempt {
    state: String,
    nonce: String,
    verifier: String,
    #[serde(flatten)]
    intent: Intent,
}

#[derive(Deserialize)]
struct Start {
    intent: Option<String>,
    next: Option<String>,
    invite: Option<String>,
}

fn local_path(value: &str, base: &Url) -> Option<String> {
    if !value.starts_with('/')
        || value.starts_with("//")
        || value.starts_with("/\\")
        || value.bytes().any(|b| b.is_ascii_control())
    {
        return None;
    }
    let url = base.join(value).ok()?;
    (url.origin() == base.origin() && !url.path().starts_with("//")).then(|| {
        let mut path = url.path().to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        if let Some(fragment) = url.fragment() {
            path.push('#');
            path.push_str(fragment);
        }
        path
    })
}

async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Start>,
) -> Result<Json<Value>, Refusal> {
    let google = configured(&state)?;
    let linking = request.intent.as_deref() == Some("link");
    let link_user_id = if linking {
        let actor = match web_session::token_hash(&headers) {
            Ok(hash) => web_session::read_identity(&state, &hash).await,
            Err(refusal) => Err(refusal),
        };
        match actor {
            Ok(identity) => Some(identity.actor.user_id),
            Err(Refusal(StatusCode::UNAUTHORIZED, _, _)) => {
                return Ok(Json(json!({"location":"/login","status":303})));
            }
            Err(refusal) => return Err(refusal),
        }
    } else {
        None
    };
    let intent = Intent {
        intent: if linking {
            Purpose::Link
        } else {
            Purpose::Login
        },
        next: request
            .next
            .as_deref()
            .and_then(|p| local_path(p, &google.origin)),
        invite: request.invite.filter(|token| {
            (20..=128).contains(&token.len())
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }),
        link_user_id,
    };
    if let Ok((url, attempt)) = google.protocol.begin(intent).await
        && let Some(cookie) = google
            .attempt_key
            .seal(&attempt, Utc::now().timestamp_millis() + 600_000)
    {
        return Ok(Json(
            json!({"status":302,"location":url.as_str(),"attempt":cookie}),
        ));
    }
    Ok(Json(
        json!({"status":303,"location":"/login?error=sso_unavailable"}),
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Verified {
    provider: &'static str,
    subject: String,
    email: String,
    email_verified: bool,
    name: Option<String>,
    hd: Option<String>,
}

enum Failure {
    StateMissing,
    StateMismatch,
    ProviderError,
    CodeRejected,
    TokenInvalid,
    ClaimsMissing,
    Unverified,
    Unavailable,
}
impl Failure {
    fn response(&self, pending: Option<&Intent>) -> Json<Value> {
        let (code, reason) = match self {
            Self::StateMissing => ("sso_state", "state_missing"),
            Self::StateMismatch => ("sso_state", "state_mismatch"),
            Self::ProviderError => ("sso_state", "idp_error"),
            Self::CodeRejected => ("sso_state", "code_rejected"),
            Self::TokenInvalid => ("sso_state", "token_invalid"),
            Self::ClaimsMissing => ("sso_state", "claims_missing"),
            Self::Unverified => ("sso_unverified", "email_unverified"),
            Self::Unavailable => ("sso_unavailable", "idp_unreachable"),
        };
        Json(json!({"ok":false,"code":code,"reason":reason,"pending":pending}))
    }
}

#[derive(Deserialize)]
struct Return {
    query: String,
    cookie: Option<String>,
}

#[derive(Deserialize)]
struct Parameters {
    state: Option<String>,
    code: Option<String>,
    error: Option<String>,
    iss: Option<String>,
}

async fn verify(
    State(state): State<AppState>,
    Json(request): Json<Return>,
) -> Result<Json<Value>, Refusal> {
    let google = configured(&state)?;
    let attempt = request
        .cookie
        .as_deref()
        .and_then(|s| {
            google
                .attempt_key
                .open::<Attempt>(s, Utc::now().timestamp_millis())
        })
        .filter(|a| !a.state.is_empty() && !a.nonce.is_empty() && a.verifier.len() >= 43);
    let Some(attempt) = attempt else {
        return Ok(Failure::StateMissing.response(None));
    };
    let intent = Some(&attempt.intent);
    let Ok(params) = serde_urlencoded::from_str::<Parameters>(&request.query) else {
        return Ok(Failure::StateMismatch.response(intent));
    };
    if params.state.as_deref() != Some(&attempt.state) {
        return Ok(Failure::StateMismatch.response(intent));
    }
    if params
        .iss
        .as_deref()
        .is_some_and(|issuer| !google.protocol.matches_issuer(issuer))
    {
        return Ok(Failure::TokenInvalid.response(intent));
    }
    if params.error.is_some() {
        return Ok(Failure::ProviderError.response(intent));
    }
    let Some(code) = params.code.filter(|code| !code.is_empty()) else {
        return Ok(Failure::CodeRejected.response(intent));
    };
    Ok(match google.protocol.redeem(&code, &attempt).await {
        Ok(claims) => Json(json!({"ok":true,"claims":claims,"pending":attempt.intent})),
        Err(failure) => failure.response(intent),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_an_attempt_sealed_by_the_previous_web_release() {
        let key = CookieKey::new("legacy-release-fixture-session-secret", "sso-google");
        // Generated from the web release's HKDF and AES-GCM envelope with a fixture IV.
        let wire = "AAECAwQFBgcICQoL.1lpNL0_cAvNsZXfB0_8ltVf_W3BTtgk1HrVBfEEAZvuKG9Rxk7Bx5h1Zo7rQvpHptKOs6FszJH05HafIYiKkdKTmLNqImZnun3Ps1jc9K2w4hdrFuCVmAhRpCCZT6caqFc3XDIByiqQvl5qW-Ij7i1NZOWXMU6EqNMQEncMWwPGyCLqcuim8OOPn38RRNi3kSjY9pW0eHSLsmf1p0hXObPKLtCohAfyjOuCmN3v-4O9CZUcFn7jCCeAszeQ1SUl-gcnJCoqkCJH1eNM7vA.kxPoK3SiWmT8XrO2W-3ccQ";
        let expiry = 2_000_000_000_000;
        let old: Attempt = key.open(wire, expiry - 1).unwrap();
        assert_eq!(old.intent.link_user_id.as_deref(), Some("member"));
        assert_eq!(old.nonce, "fixture-nonce");
        let new = key.seal(&old, expiry).unwrap();
        assert_eq!(
            key.open::<Attempt>(&new, expiry - 1).unwrap().verifier,
            old.verifier
        );
        assert!(key.open::<Attempt>(wire, expiry).is_none());
        let pending = CookieKey::new("legacy-release-fixture-session-secret", "pending-identity");
        assert!(pending.open::<Attempt>(wire, expiry - 1).is_none());
    }

    #[test]
    fn keeps_the_workspace_return_path_and_fragment() {
        let base = Url::parse("https://example.test").unwrap();
        assert_eq!(
            local_path("/org/old/../settings?tab=profile#methods", &base).as_deref(),
            Some("/org/settings?tab=profile#methods")
        );
        assert!(local_path("https://elsewhere.example/settings", &base).is_none());
    }
}
