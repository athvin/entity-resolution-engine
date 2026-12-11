//! Persisted tour progress during signed workspace navigation.

use axum::http::{Method, StatusCode};
use er_server::{AppState, pg};
use serde_json::{Value, json};

use crate::{
    common,
    pg_browser_datasets::{browser, call},
};

const ORIGIN: &str = "https://example.test";

#[tokio::test]
async fn signed_tour_records_only_the_members_progress() {
    let Some(db) = common::fresh_db("browser_tour_progress").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO erweb.users(id,email,display_name,is_super_admin)
         VALUES ('member','member@example.test','Member',false),
                ('operator','operator@example.test','Operator',true);
         INSERT INTO erweb.org_members(user_id,org,role) VALUES ('member','alpha','viewer');
         INSERT INTO erweb.user_onboarding(user_id,org,tour_kind,tour_version,completed_at,last_step)
         VALUES ('member','alpha','founder',0,now(),'old-step');",
    ).await.unwrap();
    for actor in ["member", "operator"] {
        client
            .execute(
                "INSERT INTO erweb.sessions(id,user_id,token_hash,expires_at)
             VALUES($1,$1,$2,now()+interval '1 hour')",
                &[&actor, &pg::hash_secret(actor)],
            )
            .await
            .unwrap();
    }
    client
        .batch_execute(
            "UPDATE erweb.sessions SET impersonating_org='alpha', impersonated_role='viewer',
         impersonation_expires_at=now()+interval '30 minutes' WHERE id='operator'",
        )
        .await
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let web = browser(
        AppState::with_pg("fixture-operator".into(), db.dsn().into()),
        root.path(),
        true,
    );
    let path = "/api/me/onboarding";
    let read_alpha = "/api/me/onboarding?org=alpha";
    assert_eq!(
        call(&web, Method::GET, read_alpha, None, None, Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED,
    );
    assert_eq!(
        call(
            &web,
            Method::GET,
            "/api/me/onboarding?org=beta",
            Some("member"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::NOT_FOUND,
    );
    assert_eq!(
        call(
            &web,
            Method::GET,
            read_alpha,
            Some("operator"),
            None,
            Value::Null
        )
        .await
        .1,
        json!({"onboarding":null,"workspace":"alpha"}),
    );
    let report = json!({"org":"alpha","kind":"founder","offered":true,"started":true,"lastStep":"model-trained"});
    for (actor, origin) in [("operator", Some(ORIGIN)), ("member", None)] {
        assert_eq!(
            call(
                &web,
                Method::PATCH,
                path,
                Some(actor),
                origin,
                report.clone()
            )
            .await
            .0,
            StatusCode::FORBIDDEN,
        );
    }
    for invalid in [
        json!({"org":"alpha","kind":"founder","lastStep":"unexpected space"}),
        json!({"org":"alpha","kind":"founder","offered":false}),
    ] {
        assert_eq!(
            call(
                &web,
                Method::PATCH,
                path,
                Some("member"),
                Some(ORIGIN),
                invalid
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY,
        );
    }
    assert_eq!(
        call(
            &web,
            Method::GET,
            read_alpha,
            Some("member"),
            None,
            Value::Null
        )
        .await
        .1["onboarding"]["offer"],
        json!({"show":true,"resumeAt":null}),
    );
    let (code, first) = call(
        &web,
        Method::PATCH,
        path,
        Some("member"),
        Some(ORIGIN),
        report.clone(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(first["onboarding"]["version"], 1);
    assert_eq!(first["onboarding"]["lastStep"], "model-trained");
    assert!(first["onboarding"]["completedAt"].is_null());
    assert_eq!(
        first["onboarding"]["offer"],
        json!({"show":true,"resumeAt":"model-trained"}),
    );
    assert_eq!(
        first["onboarding"]["offeredAt"],
        first["onboarding"]["startedAt"]
    );
    assert_eq!(
        call(
            &web,
            Method::PATCH,
            path,
            Some("member"),
            Some(ORIGIN),
            report
        )
        .await
        .1,
        first,
    );
    let (code, view) = call(
        &web,
        Method::GET,
        read_alpha,
        Some("member"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(view["onboarding"], first["onboarding"]);
    assert_eq!(view["workspace"], "alpha");
    let (code, dismissed) = call(
        &web,
        Method::PATCH,
        path,
        Some("member"),
        Some(ORIGIN),
        json!({"org":"alpha","kind":"founder","dismissed":true}),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(dismissed["onboarding"]["offer"]["show"], false);
}
