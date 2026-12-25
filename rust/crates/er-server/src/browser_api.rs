//! Cookie-authenticated application routes. Only the explicitly mounted
//! operations share the same origin as the static workspace UI.

mod account;
mod ai_settings;
mod ai_usage;
mod assistant;
mod bulk_field_edit;
mod config_support;
mod config_versions;
mod crawl;
mod dashboard;
mod dataset_setup;
mod impersonation;
mod invitations;
mod jobs;
mod manual_merge;
mod marketing;
mod onboarding;
mod public_contact;
mod public_counts;
mod record_corrections;
mod results;
mod results_commands;
mod segment_export;
mod sign_in;
mod sources;
mod staff;
mod tags;
mod task_facts;
mod tour;
mod workspace_landing;

use std::path::{Path as FilePath, PathBuf};

use axum::extract::{DefaultBodyLimit, Extension, OriginalUri, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
};
use serde_json::{Value, json};
use tower_http::services::{ServeDir, ServeFile};

use crate::web_session::{self, BrowserIdentity, Refusal, signed_out};
use crate::{AppState, Principal, pg, pricing};

const BROWSER_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-src 'none'; frame-ancestors 'none'; object-src 'none'; base-uri 'self'; form-action 'self'";

/// Deployment-specific browser settings. The static build is identical across environments.
#[derive(Clone)]
pub struct BrowserConfig {
    /// Shared workspace assets, mounted read-only beside the marketing release archive.
    pub asset_dir: Option<PathBuf>,
    /// Canonical web origin used to verify browser writes.
    pub origin: String,
    /// Allow the session cookie to be cleared over HTTP in local development.
    pub insecure_cookies: bool,
    /// Offer workspace tours to signed-in users.
    pub tours: bool,
    /// Include the test-fixture tour in ephemeral environments.
    pub fixture_tours: bool,
    /// Accept submissions from the public contact form.
    pub contact_intake: bool,
}

#[derive(Clone)]
struct Workspace {
    index: Bytes,
    config: BrowserConfig,
}

/// Open and validate the generated browser artifacts before the listener becomes ready.
///
/// # Errors
/// Returns a filesystem or format error if the shell or a declared package is incomplete.
pub fn app(state: AppState, dir: &FilePath, config: BrowserConfig) -> std::io::Result<Router> {
    let index = std::fs::read(dir.join("index.html"))?.into();
    let assets = ServeDir::new(
        config
            .asset_dir
            .clone()
            .unwrap_or_else(|| dir.join("assets")),
    )
    .append_index_html_on_directories(false)
    .precompressed_br()
    .precompressed_gzip();
    let routes = Router::new()
        .route("/healthz", get(crate::healthz))
        .route("/readyz", get(crate::readyz))
        .merge(pricing_routes())
        .merge(crawl::routes(dir, &config.origin))
        .merge(marketing::routes(dir, config.asset_dir.as_deref())?)
        .route_service(
            "/docs/api",
            ServeFile::new(dir.join("reference/api.html")).precompressed_gzip(),
        )
        .route_service(
            "/api/openapi",
            ServeFile::new(dir.join("reference/openapi.json")),
        )
        .route_service(
            "/legal/privacy",
            ServeFile::new(dir.join("reference/legal-privacy.html")).precompressed_gzip(),
        )
        .route_service(
            "/legal/terms",
            ServeFile::new(dir.join("reference/legal-terms.html")).precompressed_gzip(),
        )
        .route_service(
            "/legal/refunds",
            ServeFile::new(dir.join("reference/legal-refunds.html")).precompressed_gzip(),
        )
        .route_service(
            "/legal/cookies",
            ServeFile::new(dir.join("reference/legal-cookies.html")).precompressed_gzip(),
        )
        .route("/{org}", get(workspace_landing::enter))
        .route("/{org}/settings/usage", get(page))
        .route("/{org}/datasets", get(dataset_document))
        .route("/{org}/datasets/new", get(dataset_document))
        .route("/{org}/{ds}/dashboard", get(result_page))
        .route("/{org}/{ds}/sources", get(source_page))
        .route("/{org}/{ds}/sources/new", get(source_page))
        .route("/{org}/{ds}/duplicates", get(result_page))
        .route("/{org}/{ds}/records", get(result_page))
        .route("/{org}/{ds}/records/{entity_id}", get(result_page))
        .route("/{org}/{ds}/settings/config", get(result_page))
        .merge(sign_in::routes(dir))
        .merge(onboarding::routes(dir))
        .merge(account::routes())
        .merge(invitations::routes(dir))
        .route_service("/reset", ServeFile::new(dir.join("reset.html")))
        .route_service("/reset/{token}", ServeFile::new(dir.join("reset.html")))
        .merge(segment_export::routes())
        .merge(staff::routes())
        .merge(impersonation::routes())
        .merge(ai_settings::routes())
        .merge(ai_usage::routes())
        .merge(assistant::routes())
        .merge(config_support::routes())
        .merge(config_versions::routes())
        .merge(dataset_setup::routes())
        .merge(jobs::routes())
        .merge(dashboard::routes())
        .merge(tour::routes())
        .merge(results::routes())
        .merge(tags::routes())
        .merge(manual_merge::routes())
        .merge(results_commands::routes())
        .merge(record_corrections::routes())
        .merge(bulk_field_edit::routes())
        .route("/app-api/auth/session", get(session))
        .route("/app-api/auth/logout", post(logout))
        .route("/app-api/orgs/{org}/browser-context", get(context))
        .route("/app-api/orgs/{org}/record-usage", get(usage))
        .route("/app-api/orgs/{org}/datasets", get(datasets))
        .route("/app-api/orgs/{org}/datasets/{ds}/metrics", get(metrics))
        .route(
            "/app-api/orgs/{org}/datasets/{ds}/config",
            get(active_config),
        )
        .merge(sources::routes(state.max_import_bytes))
        .merge(public_contact::routes())
        .merge(public_counts::routes(dir)?)
        .nest_service("/app-assets/assets", assets)
        .layer(Extension(Workspace { index, config }))
        .layer(from_fn(browser_headers))
        .with_state(state);
    Ok(crate::trace_routes(routes))
}

pub(crate) fn pricing_routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route(
        "/api/pricing/estimate",
        post(pricing_estimate).layer(DefaultBodyLimit::max(1_024)),
    )
}

async fn pricing_estimate(
    Json(input): Json<pricing::EstimateInput>,
) -> Result<impl IntoResponse, Refusal> {
    let estimate = pricing::estimate(input).map_err(|detail| {
        Refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation",
            detail.into(),
        )
    })?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(estimate)))
}

async fn browser_headers(request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let asset =
        path.starts_with("/app-assets/assets/") || path.starts_with("/app-assets/marketing/");
    let contract = request.uri().path() == "/api/openapi";
    let crawl_metadata = matches!(request.uri().path(), "/robots.txt" | "/sitemap.xml");
    let private_referrer = matches!(path, "/login" | "/reset" | "/join" | "/welcome")
        || path.starts_with("/app-api/auth/onboarding/")
        || path.starts_with("/api/auth/sso/")
        || path.starts_with("/reset/")
        || path.starts_with("/invite/")
        || path.starts_with("/api/invites/");
    let mut response = next.run(request).await;
    let cache = if asset && response.status().is_success() {
        "public, max-age=31536000, immutable"
    } else if contract
        && (response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
    {
        "public, max-age=300"
    } else if crawl_metadata && response.status().is_success() {
        "public, max-age=0, must-revalidate"
    } else {
        "no-store"
    };
    for (name, value) in [
        ("cache-control", cache),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        (
            "strict-transport-security",
            "max-age=63072000; includeSubDomains",
        ),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
        (
            "referrer-policy",
            if private_referrer {
                "no-referrer"
            } else {
                "strict-origin-when-cross-origin"
            },
        ),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
    response
        .headers_mut()
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(BROWSER_CSP));
    response
}

fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| (key == name && !value.is_empty()).then_some(value))
}

fn session_hash(headers: &HeaderMap) -> Result<String, Refusal> {
    cookie_value(headers, "er_session")
        .map(pg::hash_secret)
        .ok_or_else(signed_out)
}

async fn identity(state: &AppState, headers: &HeaderMap) -> Result<BrowserIdentity, Refusal> {
    web_session::read_identity(state, &session_hash(headers)?).await
}

fn not_found() -> Refusal {
    Refusal(StatusCode::NOT_FOUND, "not_found", "not found".into())
}

impl BrowserIdentity {
    fn acting_org(&self) -> Option<&str> {
        self.actor
            .acting_org
            .as_deref()
            .filter(|_| self.actor.super_admin)
    }

    pub(super) fn tenant_principal(
        &self,
        org: &str,
        headers: &HeaderMap,
    ) -> Result<Principal, Refusal> {
        if !crate::valid_org_name(org) {
            return Err(not_found());
        }
        let member = self
            .grants
            .iter()
            .find(|g| g.org == org)
            .map(|g| g.role.as_str());
        let role = web_session::tenant_role(&self.actor, member, org)?;
        Ok(Principal {
            actor: format!("user:{}", self.actor.email),
            org: Some(org.to_owned()),
            role,
            trace_context: crate::forwarded_traceparent_header(headers),
        }
        .on_request_span())
    }
}

async fn session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    Ok(Json(identity(&state, &headers).await?.public_context()))
}

fn require_same_origin(web: &Workspace, headers: &HeaderMap) -> Result<(), Refusal> {
    if headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(web.config.origin.as_str())
    {
        return Err(Refusal(
            StatusCode::FORBIDDEN,
            "forbidden",
            "a same-origin request is required".into(),
        ));
    }
    Ok(())
}

async fn logout(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    require_same_origin(&web, &headers)?;
    let hash = session_hash(&headers)?;
    web_session::revoke(&state, &hash).await?;
    let cookie = if web.config.insecure_cookies {
        "er_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
    } else {
        "er_session=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0"
    };
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response())
}

async fn page(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    document(
        &state,
        &web,
        &org,
        &headers,
        &format!("/{org}/settings/usage"),
        &format!("/{org}"),
    )
    .await
}

async fn dataset_document(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let next = uri
        .path_and_query()
        .map_or(uri.path(), |path| path.as_str());
    document(&state, &web, &org, &headers, next, next).await
}

async fn source_page(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path((org, ds)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    if !crate::valid_org_name(&ds) {
        return Err(not_found());
    }
    document(&state, &web, &org, &headers, uri.path(), uri.path()).await
}

#[derive(serde::Deserialize)]
struct ResultPagePath {
    org: String,
    ds: String,
}

async fn result_page(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(path): Path<ResultPagePath>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    if path.ds.len() > 64 || !crate::valid_org_name(&path.ds) {
        return Err(not_found());
    }
    let next = uri
        .path_and_query()
        .map_or(uri.path(), |path| path.as_str());
    document(&state, &web, &path.org, &headers, next, next).await
}

fn login(next: &str) -> Response {
    let query = serde_urlencoded::to_string([("next", next)]).expect("a path can be encoded");
    Redirect::temporary(&format!("/login?{query}")).into_response()
}

async fn document(
    state: &AppState,
    web: &Workspace,
    org: &str,
    headers: &HeaderMap,
    next: &str,
    expired_next: &str,
) -> Result<Response, Refusal> {
    if !crate::valid_org_name(org) {
        return Err(not_found());
    }
    let Ok(hash) = session_hash(headers) else {
        return Ok(login(next));
    };
    let actor = match web_session::read_identity(state, &hash).await {
        Ok(actor) => actor,
        Err(error) if error.0 == StatusCode::UNAUTHORIZED => return Ok(login(expired_next)),
        Err(error) => return Err(error),
    };
    if let Some(acting_org) = actor.acting_org()
        && acting_org != org
        && crate::valid_org_name(acting_org)
    {
        return Ok(Redirect::temporary(&format!("/{acting_org}")).into_response());
    }
    actor.tenant_principal(org, headers)?;
    Ok(Html(web.index.clone()).into_response())
}

async fn context(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    Path(org): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, Refusal> {
    let actor = identity(&state, &headers).await?;
    actor.tenant_principal(&org, &headers)?;
    let mut context = actor.public_context();
    context["tours"] = json!({ "enabled": web.config.tours, "fixtures": web.config.fixture_tours });
    Ok(Json(context))
}

// Preserve the JSON error contract expected by the application. Internal storage
// errors can contain connection details and are represented by their class.
fn browser_read(response: Response) -> Result<Response, Refusal> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let (code, msg) = match status {
        StatusCode::NOT_FOUND => return Err(not_found()),
        StatusCode::FORBIDDEN => ("forbidden", "access denied"),
        StatusCode::SERVICE_UNAVAILABLE => ("lake_unavailable", "the lake is unavailable"),
        StatusCode::CONFLICT => ("dataset_not_active", "the dataset is not active"),
        _ => {
            return Err(Refusal(
                StatusCode::BAD_GATEWAY,
                "internal",
                "the read could not be completed".into(),
            ));
        }
    };
    Err(Refusal(status, code, msg.into()))
}

async fn operation_response(response: Response) -> Result<Response, Refusal> {
    let status = response.status();
    if !matches!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY | StatusCode::CONFLICT
    ) {
        return browser_read(response);
    }
    let detail = match to_bytes(response.into_body(), 8192).await {
        Ok(body) => serde_json::from_slice::<Value>(&body).ok(),
        Err(_) => None,
    };
    let message = detail
        .as_ref()
        .and_then(|value| value["detail"].as_str())
        .unwrap_or("the dataset operation was refused");
    let code = if status == StatusCode::UNPROCESSABLE_ENTITY {
        "validation"
    } else if message.starts_with("Idempotency-Key") {
        "conflict"
    } else if message.contains("dataset") {
        "dataset_not_active"
    } else {
        "org_not_active"
    };
    Err(Refusal(status, code, message.into()))
}

async fn usage(
    state: State<AppState>,
    path: Path<String>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = identity(&state, &headers)
        .await?
        .tenant_principal(&path, &headers)?;
    browser_read(
        crate::org_usage(principal, state, path)
            .await
            .into_response(),
    )
}

async fn datasets(
    state: State<AppState>,
    path: Path<String>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = identity(&state, &headers)
        .await?
        .tenant_principal(&path, &headers)?;
    browser_read(
        crate::list_datasets_route(principal, state, path)
            .await
            .into_response(),
    )
}

async fn dataset_principal(
    state: &AppState,
    path: &(String, String),
    headers: &HeaderMap,
) -> Result<Principal, Refusal> {
    dataset_access(state, path, headers)
        .await
        .map(|(_, principal)| principal)
}

async fn dataset_access(
    state: &AppState,
    (org, ds): &(String, String),
    headers: &HeaderMap,
) -> Result<(BrowserIdentity, Principal), Refusal> {
    let identity = identity(state, headers).await?;
    let principal = identity.tenant_principal(org, headers)?;
    if !crate::valid_org_name(ds) {
        return Err(not_found());
    }
    Ok((identity, principal))
}

async fn metrics(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::org_metrics(principal, state, path)
            .await
            .into_response(),
    )
}

async fn active_config(
    state: State<AppState>,
    path: Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Refusal> {
    let principal = dataset_principal(&state, &path, &headers).await?;
    browser_read(
        crate::active_config(principal, state, path)
            .await
            .into_response(),
    )
}

#[cfg(test)]
mod pricing_route_tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode, header};
    use serde_json::Value;
    use tower::ServiceExt;

    #[tokio::test]
    async fn pricing_returns_the_same_public_estimate_through_both_routes() {
        let state = crate::AppState::new("fixture-operator".to_owned());
        for app in [super::pricing_routes(), crate::app(state)] {
            let request = Request::post("/api/pricing/estimate")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"quote":{"records":201,"term":"yearly","support":false}}"#,
                ))
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let body = to_bytes(response.into_body(), 8192).await.unwrap();
            let estimate: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(estimate["quote"]["tier"]["id"], "standard");
            assert_eq!(
                estimate["quote"]["options"]["yearly"]["perYearCents"],
                187_500
            );
        }
    }
}

#[cfg(test)]
mod public_reference_tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    #[tokio::test]
    async fn serves_the_packaged_reference_and_contract_without_a_session() {
        let release = tempfile::tempdir().unwrap();
        let root = release.path();
        let reference = root.join("reference");
        std::fs::create_dir(&reference).unwrap();
        std::fs::write(root.join("index.html"), "<main>Workspace</main>").unwrap();
        std::fs::write(reference.join("api.html"), "<main>API reference</main>").unwrap();
        std::fs::write(reference.join("openapi.json"), r#"{"openapi":"3.1.0"}"#).unwrap();
        for (file, content) in [
            (
                "legal-cookies.html",
                "<main>Cookies and privacy choices</main>",
            ),
            ("legal-privacy.html", "<main>Privacy policy</main>"),
            ("legal-terms.html", "<main>Terms of service</main>"),
            ("legal-refunds.html", "<main>Refund policy</main>"),
        ] {
            std::fs::write(reference.join(file), content).unwrap();
        }
        let app = super::app(
            crate::AppState::new("fixture-operator".to_owned()),
            root,
            super::BrowserConfig {
                asset_dir: None,
                origin: "https://dupezero.com".to_owned(),
                insecure_cookies: false,
                tours: false,
                fixture_tours: false,
                contact_intake: false,
            },
        )
        .unwrap();
        for (path, expected, cache) in [
            ("/docs/api", "<main>API reference</main>", "no-store"),
            (
                "/legal/cookies",
                "<main>Cookies and privacy choices</main>",
                "no-store",
            ),
            ("/legal/privacy", "<main>Privacy policy</main>", "no-store"),
            ("/legal/terms", "<main>Terms of service</main>", "no-store"),
            ("/legal/refunds", "<main>Refund policy</main>", "no-store"),
            (
                "/api/openapi",
                r#"{"openapi":"3.1.0"}"#,
                "public, max-age=300",
            ),
        ] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], cache);
            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            assert_eq!(bytes.as_ref(), expected.as_bytes());

            let request = Request::head(path).body(Body::empty()).unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert!(
                to_bytes(response.into_body(), 1024)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
    }
}
