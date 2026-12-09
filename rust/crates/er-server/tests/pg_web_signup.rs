//! Founder provisioning phases reflect rows in the web and control stores.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

async fn status(router: &Router, user: &str) -> (StatusCode, Value) {
    let request = Request::post("/internal/web/signup/status")
        .header("authorization", format!("Session {user}"))
        .header("content-type", "application/json")
        .body(Body::from(r#"{"org":"founder-workspace"}"#))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 8192).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn only_the_founder_reads_the_workspace_phases_as_provisioning_progresses() {
    let Some(db) = common::fresh_db("web_signup").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    for user in ["founder", "other"] {
        client
            .execute(
                "INSERT INTO erweb.users(id,email,display_name) VALUES ($1,$1||'@example.test',$1)",
                &[&user],
            )
            .await
            .unwrap();
        client.execute(
            "INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",
            &[&user, &pg::hash_secret(user)],
        ).await.unwrap();
    }
    client.batch_execute(
        "INSERT INTO erweb.orgs_registry(org,display_name,provisioned_by_user,founded_by_subject,provision_state)
         VALUES ('founder-workspace','Founder workspace','founder','founder-google-subject','provisioning')",
    ).await.unwrap();
    let router = app(AppState::with_pg("operator-test".into(), db.dsn().into()));
    assert_eq!(status(&router, "other").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        status(&router, "unsigned").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status(&router, "founder").await,
        (
            StatusCode::OK,
            json!({"org":"founder-workspace","phase":"registered","failed":false})
        )
    );

    pg::ensure_org(&client, "founder-workspace", "test.yaml")
        .await
        .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "provisioning");
    let workspace = pg::get_org(&client, "founder-workspace")
        .await
        .unwrap()
        .unwrap();
    let dataset = pg::get_dataset(&client, &workspace.id, "default")
        .await
        .unwrap()
        .unwrap();
    let version = pg::create_config_version(
        &client,
        &workspace.id,
        Some(&dataset.id),
        "entity_type: person",
        "config-hash",
        "fixture",
    )
    .await
    .unwrap();
    pg::publish_config_version(
        &client,
        "founder-workspace",
        &dataset.id,
        version,
        None,
        true,
    )
    .await
    .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "dataset_ready");

    client
        .batch_execute(
            "INSERT INTO erweb.org_credentials(org,role,key_id,ciphertext,nonce)
         SELECT 'founder-workspace',role::erweb.org_role,role,'fixture','fixture'
         FROM unnest(ARRAY['viewer','steward','admin']) AS roles(role)",
        )
        .await
        .unwrap();
    assert_eq!(status(&router, "founder").await.1["phase"], "keys_ready");
    client
        .batch_execute(
            "UPDATE erweb.orgs_registry SET provision_state='ready' WHERE org='founder-workspace'",
        )
        .await
        .unwrap();
    assert_eq!(
        status(&router, "founder").await,
        (
            StatusCode::OK,
            json!({"org":"founder-workspace","phase":"active","failed":false})
        )
    );
}
