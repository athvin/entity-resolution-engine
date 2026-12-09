//! Discover the configured issuer and redeem its authorization code with PKCE.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use jsonwebtoken::{Algorithm, decode_header, jwk::JwkSet};
use oauth2::{
    AccessToken, AuthUrl, AuthorizationCode, Client, ClientId, ClientSecret, CsrfToken,
    EndpointNotSet, EndpointSet, ExtraTokenFields, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, RequestTokenError, Scope, StandardRevocableToken, StandardTokenResponse,
    TokenResponse, TokenUrl,
    basic::{
        BasicErrorResponse, BasicRevocationErrorResponse, BasicTokenIntrospectionResponse,
        BasicTokenType,
    },
};
use reqwest::{Client as Http, Url};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use super::{Attempt, Failure, Intent, Verified, token};
use crate::pg;

#[derive(Debug, Deserialize, Serialize)]
struct IdTokenResponse {
    id_token: Option<AccessToken>,
}
impl ExtraTokenFields for IdTokenResponse {}

type OAuth = Client<
    BasicErrorResponse,
    StandardTokenResponse<IdTokenResponse, BasicTokenType>,
    BasicTokenIntrospectionResponse,
    StandardRevocableToken,
    BasicRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointSet,
>;

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: Url,
    token_endpoint: Url,
    jwks_uri: Url,
}

struct Provider {
    oauth: OAuth,
    http: Http,
    keys: JwkSet,
}

#[derive(Default)]
struct Cache {
    provider: Option<(Instant, Arc<Provider>)>,
    last_attempt: Option<Instant>,
}

pub(super) struct Protocol {
    id: String,
    secret: String,
    redirect: String,
    issuer: String,
    cache: Mutex<Cache>,
}

const FRESH: Duration = Duration::from_secs(300);
const RETRY_AFTER: Duration = Duration::from_secs(30);

impl Protocol {
    pub(super) fn new(id: String, secret: String, redirect: String, issuer: String) -> Self {
        Self {
            id,
            secret,
            redirect,
            issuer,
            cache: Mutex::new(Cache::default()),
        }
    }

    pub(super) fn matches_issuer(&self, issuer: &str) -> bool {
        self.issuer == issuer
    }

    async fn discover(&self) -> Result<Provider, Failure> {
        let issuer = Url::parse(&self.issuer).map_err(|_| Failure::Unavailable)?;
        if !super::https_or_loopback(&issuer)
            || issuer.query().is_some()
            || issuer.fragment().is_some()
        {
            return Err(Failure::Unavailable);
        }
        let http = Http::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Failure::Unavailable)?;
        let uri = format!(
            "{}/.well-known/openid-configuration",
            self.issuer.trim_end_matches('/')
        );
        let metadata: Discovery = http
            .get(uri)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|_| Failure::Unavailable)?
            .json()
            .await
            .map_err(|_| Failure::Unavailable)?;
        // Google uses several HTTPS origins. Plain HTTP is available only to a
        // local test issuer whose endpoints share its exact loopback origin.
        if metadata.issuer != self.issuer
            || [
                &metadata.authorization_endpoint,
                &metadata.token_endpoint,
                &metadata.jwks_uri,
            ]
            .iter()
            .any(|url| {
                !(url.scheme() == "https"
                    || issuer.scheme() == "http" && issuer.origin() == url.origin())
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.fragment().is_some()
            })
        {
            return Err(Failure::Unavailable);
        }
        let keys: JwkSet = http
            .get(metadata.jwks_uri)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|_| Failure::Unavailable)?
            .json()
            .await
            .map_err(|_| Failure::Unavailable)?;
        let oauth = Client::new(ClientId::new(self.id.clone()))
            .set_client_secret(ClientSecret::new(self.secret.clone()))
            .set_auth_uri(AuthUrl::from_url(metadata.authorization_endpoint))
            .set_token_uri(TokenUrl::from_url(metadata.token_endpoint))
            .set_redirect_uri(
                RedirectUrl::new(self.redirect.clone()).map_err(|_| Failure::Unavailable)?,
            );
        crate::satoken::install_jwt_provider();
        Ok(Provider { oauth, http, keys })
    }

    async fn provider(&self, max_age: Duration) -> Result<Arc<Provider>, Failure> {
        let mut cache = self.cache.lock().await;
        if let Some((at, provider)) = &cache.provider
            && at.elapsed() < max_age
        {
            return Ok(Arc::clone(provider));
        }
        if cache
            .last_attempt
            .is_some_and(|at| at.elapsed() < RETRY_AFTER)
        {
            return Err(Failure::Unavailable);
        }
        cache.last_attempt = Some(Instant::now());
        let provider = Arc::new(self.discover().await?);
        cache.provider = Some((Instant::now(), Arc::clone(&provider)));
        Ok(provider)
    }

    pub(super) async fn begin(&self, intent: Intent) -> Result<(Url, Attempt), Failure> {
        let provider = self.provider(FRESH).await?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let nonce = pg::random_token(32);
        let (url, state) = provider
            .oauth
            .authorize_url(CsrfToken::new_random)
            .add_scope(Scope::new("openid".into()))
            .add_scope(Scope::new("email".into()))
            .add_scope(Scope::new("profile".into()))
            .add_extra_param("nonce", &nonce)
            .add_extra_param("prompt", "select_account")
            .set_pkce_challenge(challenge)
            .url();
        Ok((
            url,
            Attempt {
                state: state.into_secret(),
                nonce,
                verifier: verifier.into_secret(),
                intent,
            },
        ))
    }

    pub(super) async fn redeem(&self, code: &str, attempt: &Attempt) -> Result<Verified, Failure> {
        let provider = self.provider(FRESH).await?;
        let response = provider
            .oauth
            .exchange_code(AuthorizationCode::new(code.to_owned()))
            .set_pkce_verifier(PkceCodeVerifier::new(attempt.verifier.clone()))
            .request_async(&provider.http)
            .await
            .map_err(|error| match error {
                RequestTokenError::Request(_) => Failure::Unavailable,
                _ => Failure::CodeRejected,
            })?;
        let jwt = response
            .extra_fields()
            .id_token
            .as_ref()
            .ok_or(Failure::ClaimsMissing)?
            .secret();
        let header = decode_header(jwt).map_err(|_| Failure::TokenInvalid)?;
        if header.alg != Algorithm::RS256 {
            return Err(Failure::TokenInvalid);
        }
        let kid = header.kid.ok_or(Failure::TokenInvalid)?;
        let key = if let Some(key) = token::signing_key(&provider.keys, &kid) {
            key
        } else {
            let updated = self.provider(RETRY_AFTER).await?;
            token::signing_key(&updated.keys, &kid).ok_or(Failure::TokenInvalid)?
        };
        token::verify(
            jwt,
            &key,
            &self.issuer,
            &self.id,
            &attempt.nonce,
            response.access_token().secret(),
        )
    }
}
