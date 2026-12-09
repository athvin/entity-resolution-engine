//! The same-origin intake for the public contact form.
use axum::extract::{DefaultBodyLimit, Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde_json::json;

use super::{Workspace, require_same_origin};
use crate::AppState;
use crate::contact::{Submission, accept_browser_contact};

const MAX_BYTES: usize = 16_384;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/contact",
        get(availability)
            .post(submit)
            .layer(DefaultBodyLimit::max(MAX_BYTES)),
    )
}

async fn availability(Extension(web): Extension<Workspace>) -> Response {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "enabled": web.config.contact_intake })),
    )
        .into_response()
}

async fn submit(
    State(state): State<AppState>,
    Extension(web): Extension<Workspace>,
    headers: HeaderMap,
    submission: Result<Json<Submission>, JsonRejection>,
) -> Response {
    if !web.config.contact_intake {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if require_same_origin(&web, &headers).is_err() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next().map(str::trim));
    if content_type != Some("application/json") {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    let Json(submission) = match submission {
        Ok(data) => data,
        Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        }
        Err(_) => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
    };
    match accept_browser_contact(&state, submission).await {
        Ok(receipt) => (StatusCode::ACCEPTED, Json(json!({ "receipt": receipt }))).into_response(),
        Err(status) => status.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    fn contact_router(enabled: bool) -> Router {
        let site = tempfile::tempdir().unwrap();
        std::fs::write(site.path().join("index.html"), "<main>Workspace</main>").unwrap();
        crate::browser_api::app(
            AppState::new("test-operator".into()),
            site.path(),
            crate::browser_api::BrowserConfig {
                asset_dir: None,
                origin: "https://example.test".into(),
                insecure_cookies: false,
                tours: false,
                fixture_tours: false,
                contact_intake: enabled,
            },
        )
        .unwrap()
    }

    async fn post_status(app: &Router, origin: &str, media: &str, body: Body) -> StatusCode {
        let request = Request::post("/api/contact")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, media)
            .body(body)
            .unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    #[tokio::test]
    async fn the_public_form_reports_availability_and_keeps_intake_refusals() {
        let enabled = contact_router(true);
        let disabled = contact_router(false);
        for (app, expected) in [(&enabled, true), (&disabled, false)] {
            let response = app
                .clone()
                .oneshot(Request::get("/api/contact").body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let body = to_bytes(response.into_body(), 128).await.unwrap();
            let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(value, json!({ "enabled": expected }));
        }
        assert_eq!(
            post_status(
                &disabled,
                "https://example.test",
                "application/json",
                Body::from("{}")
            )
            .await,
            StatusCode::SERVICE_UNAVAILABLE,
        );
        for (origin, media, body, expected) in [
            (
                "https://other.example.test",
                "application/json",
                "{}".into(),
                StatusCode::FORBIDDEN,
            ),
            (
                "https://example.test",
                "text/plain",
                "{}".into(),
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ),
            (
                "https://example.test",
                "application/json",
                "{".into(),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                "https://example.test",
                "application/json",
                " ".repeat(MAX_BYTES + 1),
                StatusCode::PAYLOAD_TOO_LARGE,
            ),
        ] {
            assert_eq!(
                post_status(&enabled, origin, media, Body::from(body)).await,
                expected
            );
        }
    }
}
