//! Google discovery, PKCE and verification. Product decisions consume verified claims.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::Utc;
use oidc_http::Url;
use openid::{
    Client, CompactJson, CustomClaims, Discovered, Options, Prompt, StandardClaims, Token,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{Attempt, Failure, Intent, Verified};
use crate::pg;

#[derive(Clone, Deserialize, Serialize)]
#[serde(try_from = "serde_json::Value")]
struct GoogleClaims {
    #[serde(flatten)]
    standard: StandardClaims,
    hd: Option<String>,
    #[serde(skip)]
    exact_issuer: String,
}

// Keep the issuer exactly as signed. URL parsing normalizes spelling such as
// a trailing slash, while OpenID Connect issuer identifiers compare as strings.
impl TryFrom<serde_json::Value> for GoogleClaims {
    type Error = serde_json::Error;

    fn try_from(value: serde_json::Value) -> Result<Self, Self::Error> {
        let exact_issuer = value["iss"].as_str().unwrap_or_default().to_owned();
        let hd = value["hd"].as_str().map(str::to_owned);
        Ok(Self {
            standard: serde_json::from_value(value)?,
            hd,
            exact_issuer,
        })
    }
}
impl CompactJson for GoogleClaims {}
impl CustomClaims for GoogleClaims {
    fn standard_claims(&self) -> &StandardClaims {
        &self.standard
    }
}

type GoogleClient = Client<Discovered, GoogleClaims>;

pub(super) struct Protocol {
    id: String,
    secret: String,
    redirect: String,
    issuer: String,
    cached: Mutex<Option<(Instant, Arc<GoogleClient>)>>,
}

impl Protocol {
    pub(super) fn new(id: String, secret: String, redirect: String, issuer: String) -> Self {
        Self {
            id,
            secret,
            redirect,
            issuer,
            cached: Mutex::new(None),
        }
    }

    pub(super) fn matches_issuer(&self, issuer: &str) -> bool {
        self.issuer == issuer
    }

    async fn client(&self, max_age: Duration) -> Result<Arc<GoogleClient>, Failure> {
        let mut cached = self.cached.lock().await;
        if let Some((since, client)) = cached.as_ref()
            && since.elapsed() < max_age
        {
            return Ok(Arc::clone(client));
        }
        let issuer = Url::parse(&self.issuer).map_err(|_| Failure::Unavailable)?;
        if !super::https_or_loopback(&issuer) {
            return Err(Failure::Unavailable);
        }
        er_pg_tls::install_default_provider();
        let http = oidc_http::Client::builder()
            .redirect(oidc_http::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Failure::Unavailable)?;
        let client = if issuer.scheme() == "http" {
            GoogleClient::discover_with_client_insecure(
                http,
                self.id.clone(),
                self.secret.clone(),
                self.redirect.clone(),
                issuer,
            )
            .await
        } else {
            GoogleClient::discover_with_client(
                http,
                self.id.clone(),
                self.secret.clone(),
                self.redirect.clone(),
                issuer,
            )
            .await
        }
        .map_err(|_| Failure::Unavailable)?;
        let client = Arc::new(client);
        *cached = Some((Instant::now(), Arc::clone(&client)));
        Ok(client)
    }

    pub(super) async fn begin(&self, intent: Intent) -> Result<(Url, Attempt), Failure> {
        let client = self.client(Duration::from_secs(300)).await?;
        let state = pg::random_token(32);
        let nonce = pg::random_token(32);
        let (url, pkce) = client.auth_url_with_new_pkce(&Options {
            state: Some(state.clone()),
            nonce: Some(nonce.clone()),
            scope: Some("openid email profile".into()),
            prompt: Some([Prompt::SelectAccount].into()),
            ..Options::default()
        });
        Ok((
            url,
            Attempt {
                state,
                nonce,
                verifier: pkce.code_verifier().to_owned(),
                intent,
            },
        ))
    }

    pub(super) async fn redeem(&self, code: &str, attempt: &Attempt) -> Result<Verified, Failure> {
        let client = self.client(Duration::from_secs(300)).await?;
        let bearer = client
            .request_token_pkce(code, Some(&attempt.verifier))
            .await
            .map_err(|error| match error {
                openid::error::ClientError::Reqwest(_) => Failure::Unavailable,
                _ => Failure::CodeRejected,
            })?;
        let mut token: Token<GoogleClaims> = bearer.into();
        let id_token = token.id_token.as_mut().ok_or(Failure::ClaimsMissing)?;
        let header = id_token
            .unverified_header()
            .map_err(|_| Failure::TokenInvalid)?;
        if header.registered.algorithm != openid::biscuit::jwa::SignatureAlgorithm::RS256 {
            return Err(Failure::TokenInvalid);
        }
        // Providers publish new signing keys between cache refreshes. Limit rediscovery to once
        // per thirty seconds and verify the same signed token using the refreshed key set.
        let verified_by = match client.decode_token(id_token) {
            Ok(()) => client,
            Err(_) => {
                let fresh = self.client(Duration::from_secs(30)).await?;
                if Arc::ptr_eq(&client, &fresh) {
                    return Err(Failure::TokenInvalid);
                }
                fresh
                    .decode_token(id_token)
                    .map_err(|_| Failure::TokenInvalid)?;
                fresh
            }
        };
        verified_by
            .validate_token(id_token, attempt.nonce.as_str(), None)
            .map_err(|_| Failure::TokenInvalid)?;
        let claims = id_token.payload().map_err(|_| Failure::TokenInvalid)?;
        if !self.matches_issuer(&claims.exact_issuer)
            || claims.standard.iat > Utc::now().timestamp() + 30
        {
            return Err(Failure::TokenInvalid);
        }
        let user = &claims.standard.userinfo;
        let email = user
            .email
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if email.is_empty() || user.sub.is_empty() {
            return Err(Failure::ClaimsMissing);
        }
        if !user.email_verified {
            return Err(Failure::Unverified);
        }
        Ok(Verified {
            provider: "google",
            subject: user.sub.clone(),
            email,
            email_verified: true,
            name: user
                .name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            hd: claims
                .hd
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase),
        })
    }
}
