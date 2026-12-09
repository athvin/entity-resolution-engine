//! The public HTTP listener for API-key clients. It checks the actual route
//! selected by axum against the compiled public contract before its handler runs.

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{AppState, TRACEPARENT_HEADER, acceptable_traceparent, build_routes, ct_eq};

const PUBLIC_ROUTES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/customer_routes.rs"));

/// Serve the published operations, plus the same liveness and readiness probes
/// as the private listener. The private listener retains its operator access.
pub fn app(mut state: AppState) -> Router {
    let operator_hash: [u8; 32] = Sha256::digest(state.operator_token.as_bytes()).into();
    state.operator_token.clear();
    build_routes(state).layer(from_fn_with_state(operator_hash, customer_request))
}

fn problem(status: StatusCode, detail: &str) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "detail": detail })),
    )
        .into_response()
}

async fn customer_request(
    axum::extract::State(operator_hash): axum::extract::State<[u8; 32]>,
    mut request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path();
    let template = request
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str);
    if template.is_none_or(|t| PUBLIC_ROUTES.binary_search(&(method.as_str(), t)).is_err()) {
        return problem(
            StatusCode::NOT_FOUND,
            &format!("no {method} {path} in the public API"),
        );
    }
    let probe = matches!(template, Some("/healthz" | "/readyz"));
    let incoming = std::mem::take(request.headers_mut());
    if !probe {
        let auth = incoming
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .map(str::trim);
        let Some((auth, key)) = auth.and_then(|auth| {
            let key = auth.strip_prefix("Bearer ")?;
            (!key.is_empty() && !key.chars().any(char::is_whitespace)).then_some((auth, key))
        }) else {
            return problem(
                StatusCode::UNAUTHORIZED,
                "an API key is required: send Authorization: Bearer <key>",
            );
        };
        if ct_eq(&Sha256::digest(key.as_bytes()), &operator_hash) {
            return problem(StatusCode::UNAUTHORIZED, "invalid credential");
        }
        let mut auth = HeaderValue::from_str(auth).expect("trimmed ASCII header value");
        auth.set_sensitive(true);
        request.headers_mut().insert(header::AUTHORIZATION, auth);
    }
    copy_headers(
        &incoming,
        request.headers_mut(),
        &["content-type", "idempotency-key"],
    );
    let trace = incoming
        .get(TRACEPARENT_HEADER)
        .filter(|v| v.to_str().is_ok_and(acceptable_traceparent))
        .cloned()
        .unwrap_or_else(fresh_traceparent);
    request.headers_mut().insert(TRACEPARENT_HEADER, trace);
    if matches!(method, Method::GET | Method::DELETE) {
        *request.body_mut() = axum::body::Body::empty();
    }
    let mut response = next.run(request).await;
    let original = std::mem::take(response.headers_mut());
    copy_headers(
        &original,
        response.headers_mut(),
        &[
            "content-type",
            "content-disposition",
            "idempotent-replayed",
            "retry-after",
            "x-er-snapshot",
            "x-er-next-cursor",
        ],
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn copy_headers(source: &HeaderMap, target: &mut HeaderMap, names: &[&'static str]) {
    for &name in names {
        if let Some(value) = source.get(name) {
            target.insert(name, value.clone());
        }
    }
}

fn fresh_traceparent() -> HeaderValue {
    use rand::Rng;
    fn random_id<const N: usize>() -> String {
        let mut bytes = [0; N];
        loop {
            rand::rng().fill_bytes(&mut bytes);
            if bytes.iter().any(|b| *b != 0) {
                return hex::encode(bytes);
            }
        }
    }
    let trace = random_id::<16>();
    let span = random_id::<8>();
    HeaderValue::from_str(&format!("00-{trace}-{span}-01")).expect("hex trace context is ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use std::{collections::BTreeSet, fs, path::Path};
    use tower::ServiceExt;

    #[test]
    fn served_operations_match_the_published_contract() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../frontend/src/lib/api/openapi.public.json");
        let doc: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        let mut published = BTreeSet::new();
        for (template, route) in doc["paths"].as_object().unwrap() {
            for method in route.as_object().unwrap().keys() {
                if matches!(method.as_str(), "get" | "post" | "put" | "patch" | "delete") {
                    published.insert((method.to_ascii_uppercase(), template.clone()));
                }
            }
        }
        let served = PUBLIC_ROUTES
            .iter()
            .map(|&(m, p)| (m.to_owned(), p.to_owned()))
            .collect::<BTreeSet<_>>();
        assert!(served.len() > 100);
        assert_eq!(served, published);
    }

    async fn send(
        app: &Router,
        method: Method,
        path: &str,
        auth: &str,
    ) -> (StatusCode, serde_json::Value) {
        let request = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, auth)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), 2048).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn customer_listener_serves_health_and_only_customer_methods_and_credentials() {
        let router = app(AppState::new("local-operator".into()));
        assert_eq!(
            send(&router, Method::GET, "/healthz", "").await.0,
            StatusCode::OK
        );
        let (status, error) = send(&router, Method::GET, "/v1/orgs/acme/usage", "").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(
            error["detail"]
                .as_str()
                .unwrap()
                .contains("an API key is required")
        );
        let (status, error) = send(
            &router,
            Method::GET,
            "/v1/orgs/acme/usage",
            "Bearer local-operator",
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(error["detail"], "invalid credential");
        for (method, path) in [
            (Method::POST, "/v1/orgs"),
            (Method::POST, "/v1/internal/attempts/report"),
            (Method::GET, "/api/auth/session"),
            (Method::PUT, "/v1/orgs/acme/usage"),
        ] {
            let (status, value) = send(&router, method, path, "Bearer local-operator").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(value["detail"].as_str().unwrap().contains("public API"));
        }
    }

    #[tokio::test]
    async fn customer_request_forwards_body_idempotency_and_valid_trace_only() {
        let router = Router::new()
            .route(
                "/v1/orgs/{org}/datasets/{ds}/records/ingest",
                axum::routing::post(|headers: HeaderMap, body: Body| async move {
                    assert_eq!(headers[header::AUTHORIZATION], "Bearer tenant-key");
                    assert_eq!(headers["idempotency-key"], "batch-1");
                    assert!(acceptable_traceparent(
                        headers[TRACEPARENT_HEADER].to_str().unwrap()
                    ));
                    assert!(!headers.contains_key("cookie"));
                    assert!(!headers.contains_key("x-acting-user"));
                    assert!(!headers.contains_key("x-er-ai-key"));
                    (
                        [
                            (header::CONTENT_DISPOSITION.as_str(), "attachment"),
                            ("x-er-next-cursor", "next"),
                            ("x-private", "internal"),
                        ],
                        body,
                    )
                        .into_response()
                }),
            )
            .layer(from_fn_with_state([0; 32], customer_request));
        let request = axum::http::Request::post("/v1/orgs/acme/datasets/default/records/ingest")
            .header(header::AUTHORIZATION, "Bearer tenant-key")
            .header("cookie", "er_session=session")
            .header("x-acting-user", "user")
            .header("x-er-ai-key", "input")
            .header("idempotency-key", "batch-1")
            .header(TRACEPARENT_HEADER, "invalid")
            .body(Body::from("records"))
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-er-next-cursor"], "next");
        assert_eq!(
            response.headers()[header::CONTENT_DISPOSITION],
            "attachment"
        );
        assert!(!response.headers().contains_key("x-private"));
        assert_eq!(
            to_bytes(response.into_body(), 1024).await.unwrap(),
            "records"
        );
    }
}
