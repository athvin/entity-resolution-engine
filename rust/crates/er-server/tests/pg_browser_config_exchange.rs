//! Cross-workspace configuration reads and drafts through signed browser sessions.

use axum::http::{Method, StatusCode};
use er_server::{AppState, customer_api, pg};
use serde_json::{Value, json};

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ORIGIN: &str = "https://example.test";
const ALPHA: &str = "/api/orgs/alpha/datasets/default/config/promote";
const BETA: &str = "/api/orgs/beta/datasets/default/config/promote";
const PERSON_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

#[tokio::test]
async fn comparison_and_copy_require_admin_access_to_both_workspaces() {
    let Some(db) = common::fresh_db("browser_config_exchange").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO public.orgs (id,name,config_path,state) VALUES
         ('alpha-id','alpha','alpha.yaml','active'),('beta-id','beta','beta.yaml','active');
         INSERT INTO public.datasets (id,org_id,name,entity_type,config_path,state) VALUES
         ('alpha-ds','alpha-id','default','person','alpha.yaml','active'),
         ('beta-ds','beta-id','default','person','beta.yaml','active');
         INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES
         ('dual','dual@example.test','Dual',false),('one','one@example.test','One',false),
         ('viewer','viewer@example.test','Viewer',false),('staff','staff@example.test','Staff',true);
         INSERT INTO erweb.org_members (user_id,org,role) VALUES
         ('dual','alpha','admin'),('dual','beta','admin'),('one','alpha','admin'),
         ('viewer','alpha','viewer'),('viewer','beta','viewer');",
    ).await.unwrap();
    for actor in ["dual", "one", "viewer", "staff"] {
        client
            .execute(
                "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
             VALUES ($1,$1,$2,now()+interval '1 hour')",
                &[&actor, &pg::hash_secret(actor)],
            )
            .await
            .unwrap();
    }
    client
        .execute(
            "UPDATE erweb.sessions SET impersonating_org='alpha', impersonated_role='admin',
         impersonation_expires_at=now()+interval '15 minutes' WHERE id='staff'",
            &[],
        )
        .await
        .unwrap();
    let tuned = PERSON_YAML.replace("auto_merge: 0.95", "auto_merge: 0.96");
    assert_ne!(tuned, PERSON_YAML);
    for (org, ds, yaml) in [
        ("alpha-id", "alpha-ds", PERSON_YAML),
        ("beta-id", "beta-ds", &tuned),
    ] {
        let version =
            pg::create_config_version(&client, org, Some(ds), yaml, "fixture", "operator")
                .await
                .unwrap();
        pg::publish_config_version(&client, org, ds, version, None, false)
            .await
            .unwrap();
    }
    let same_yaml_draft = pg::create_config_version(
        &client,
        "beta-id",
        Some("beta-ds"),
        PERSON_YAML,
        "fixture-2",
        "operator",
    )
    .await
    .unwrap();
    let (_, key) = pg::issue_key(&client, "alpha-id", "admin").await.unwrap();
    let state = AppState::with_pg("fixture-operator".into(), db.dsn().to_owned());
    let web = browser(state.clone(), dir.path(), false);
    let api = customer_api::app(state);

    for method in [Method::POST, Method::PUT] {
        let field = if method == Method::POST {
            "against"
        } else {
            "from"
        };
        for (path, other) in [(ALPHA, "beta"), (BETA, "alpha")] {
            for (actor, expected) in [
                ("one", StatusCode::NOT_FOUND),
                ("viewer", StatusCode::FORBIDDEN),
                ("staff", StatusCode::NOT_FOUND),
            ] {
                let (status, body) = call(
                    &web,
                    method.clone(),
                    path,
                    Some(actor),
                    Some(ORIGIN),
                    json!({ (field): other }),
                )
                .await;
                assert_eq!(status, expected, "{method} {path} via {actor}: {body}");
            }
        }
        let (status, _) = call(
            &web,
            method,
            ALPHA,
            Some("dual"),
            None,
            json!({ (field): "beta" }),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let (status, comparison) = call(
        &web,
        Method::POST,
        ALPHA,
        Some("dual"),
        Some(ORIGIN),
        json!({"against":"beta"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{comparison}");
    assert_eq!(comparison["my_yaml"], PERSON_YAML);
    assert_eq!(comparison["their_yaml"], tuned);
    assert_eq!(comparison["their_version"], 1);
    assert!(
        pg::get_config_version(&client, "alpha-ds", 2)
            .await
            .unwrap()
            .is_none()
    );

    let (status, receipt) = call(
        &web,
        Method::PUT,
        ALPHA,
        Some("dual"),
        Some(ORIGIN),
        json!({"from":"beta","version":same_yaml_draft}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{receipt}");
    assert_eq!(receipt["imported_from"], "beta");
    assert_eq!(receipt["imported_version"], same_yaml_draft);
    assert_eq!(receipt["version"]["state"], "draft");
    assert_eq!(receipt["version"]["version"], 2);
    let (status, published) = call(
        &api,
        Method::GET,
        "/v1/orgs/alpha/datasets/default/config",
        Some(&key),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    assert_eq!(published["version"], 1);
    let (status, visible) = call(
        &api,
        Method::GET,
        "/v1/orgs/alpha/datasets/default/config/versions/2",
        Some(&key),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{visible}");
    assert_eq!(visible["yaml"], PERSON_YAML);
}
