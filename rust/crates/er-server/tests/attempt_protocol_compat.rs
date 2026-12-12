//! N-1/N attempt-channel compatibility fixtures (#1588). Reaching the
//! in-memory backend's 501 proves the route accepted and deserialized the body;
//! strict unknown-field rejection instead returns 422 before the handler.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use er_server::{AppState, app};
use tower::ServiceExt;

#[tokio::test]
async fn old_and_new_attempt_bodies_deserialize() {
    for operation in ["start", "heartbeat", "finish", "remote"] {
        for fixture in ["minimal", "extra"] {
            let body = match (operation, fixture) {
                ("start", "minimal") => {
                    include_str!("../../../../fixtures/attempt-protocol/start-minimal.json")
                }
                ("start", "extra") => {
                    include_str!("../../../../fixtures/attempt-protocol/start-extra.json")
                }
                ("heartbeat", "minimal") => {
                    include_str!("../../../../fixtures/attempt-protocol/heartbeat-minimal.json")
                }
                ("heartbeat", "extra") => {
                    include_str!("../../../../fixtures/attempt-protocol/heartbeat-extra.json")
                }
                ("finish", "minimal") => {
                    include_str!("../../../../fixtures/attempt-protocol/finish-minimal.json")
                }
                ("finish", "extra") => {
                    include_str!("../../../../fixtures/attempt-protocol/finish-extra.json")
                }
                ("remote", "minimal") => {
                    include_str!("../../../../fixtures/attempt-protocol/remote-minimal.json")
                }
                ("remote", "extra") => {
                    include_str!("../../../../fixtures/attempt-protocol/remote-extra.json")
                }
                _ => unreachable!(),
            };
            let response = app(AppState::new("op-secret".to_string()))
                .oneshot(
                    Request::post(format!("/v1/internal/attempts/attempt-1/{operation}"))
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::NOT_IMPLEMENTED,
                "{operation}/{fixture} did not reach the handler"
            );
        }
    }
}
