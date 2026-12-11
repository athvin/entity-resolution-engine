//! A staff session's established browser audit travels with its Sources operation.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const BASE: &str = "/app-api/orgs/acme/datasets/default/sources";
const ORIGIN: &str = "https://example.test";
const TRACE_ID: &str = "147d307f665adcd54db388ded53512ec";
const TRACE_PARENT: &str = "00-147d307f665adcd54db388ded53512ec-18dfc67de833157a-01";
const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

async fn post(
    web: &Router,
    path: &str,
    session: &str,
    content_type: &str,
    body: String,
) -> (StatusCode, Value) {
    let response = web
        .clone()
        .oneshot(
            Request::post(format!("{BASE}/{path}"))
                .header(header::COOKIE, format!("er_session={session}"))
                .header(header::ORIGIN, ORIGIN)
                .header(header::CONTENT_TYPE, content_type)
                .header("traceparent", TRACE_PARENT)
                .header("Idempotency-Key", "audit-activation")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 32 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn json_post(web: &Router, path: &str, session: &str, body: &Value) -> (StatusCode, Value) {
    post(web, path, session, "application/json", body.to_string()).await
}

fn upload(review: &Value, csv: &str) -> String {
    format!(
        "--audit\r\nContent-Disposition: form-data; name=\"review\"\r\n\r\n{review}\r\n\
         --audit\r\nContent-Disposition: form-data; name=\"file\"; filename=\"sample.csv\"\r\n\r\n{csv}\r\n\
         --audit--\r\n"
    )
}

#[tokio::test]
async fn successful_staff_source_actions_keep_their_verified_session_audit() {
    let Some(db) = common::fresh_db("browser_sources_audit").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let yaml_path = dir.path().join("config.yaml");
    std::fs::write(&yaml_path, YAML).unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    let state = AppState::with_pg("op-secret".into(), db.dsn().into());
    let private = app(state.clone());
    let web = browser(state, dir.path(), false);
    let (created, _) = call(
        &private,
        Method::POST,
        "/v1/orgs",
        Some("op-secret"),
        None,
        json!({"name":"acme","config_path":yaml_path,"drop_root":dir.path().join("drop")}),
    )
    .await;
    assert_eq!(created, StatusCode::CREATED);
    let org = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let dataset = pg::default_dataset_id(&client, &org)
        .await
        .unwrap()
        .unwrap();
    let hash = er_config::config_hash(&er_config::load_config_str(YAML).unwrap());
    let version = pg::create_config_version(&client, &org, Some(&dataset), YAML, &hash, "seed")
        .await
        .unwrap();
    pg::publish_config_version(&client, "acme", &dataset, version, None, true)
        .await
        .unwrap();

    client
        .batch_execute(
            "INSERT INTO erweb.users (id,email,display_name,is_super_admin)
             VALUES ('staff','staff@example.test','Staff',true),('member','member@example.test','Member',false);
             INSERT INTO erweb.org_members (user_id,org,role) VALUES ('member','acme','steward');",
        )
        .await
        .unwrap();
    for role in ["viewer", "steward", "admin"] {
        client
            .execute(
                "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
                 VALUES ($1,'staff',$2,now()+interval '1 hour','acme',$1::text::erweb.org_role,now()+interval '30 minutes')",
                &[&role, &pg::hash_secret(role)],
            )
            .await
            .unwrap();
    }
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
             VALUES ('member','member',$1,now()+interval '1 hour')",
            &[&pg::hash_secret("member")],
        )
        .await
        .unwrap();

    let mapping = json!({"columns":["row_id","change_time","first_name"]});
    assert_eq!(
        json_post(&web, "mapping", "viewer", &mapping).await.0,
        StatusCode::FORBIDDEN,
    );
    let ordinary = json_post(&web, "mapping", "member", &mapping).await;
    assert_eq!(ordinary.0, StatusCode::OK);
    assert_eq!(
        ordinary,
        json_post(&web, "mapping", "steward", &mapping).await
    );
    let analysis = json!({"sample":{"row_count": 3, "columns": [
        {"name":"row_id","fill_rate":1.0,"distinct_ratio":1.0,"shapes":["a-9"]}
    ]}});
    let (status, payload) = json_post(&web, "analysis", "steward", &analysis).await;
    assert_eq!(status, StatusCode::OK, "{payload}");

    let attributes = er_config::canonical_attributes(er_config::EntityType::Person);
    let mappings: Vec<_> = attributes
        .iter()
        .map(|attribute| json!({"attribute":attribute,"column":attribute}))
        .collect();
    let review = json!({"base_version":version,"name":"audited_feed","priority_rank":99,
        "record_id_column":"row_id","updated_at_column":"change_time",
        "date_format":"%Y-%m-%d","mappings":mappings});
    assert_eq!(
        json_post(&web, "drafts", "steward", &review).await.0,
        StatusCode::FORBIDDEN
    );

    // A failure on the second write cannot commit the draft on its own.
    let drafts = || async {
        client
            .query_one(
                "SELECT count(*) FROM public.config_versions WHERE dataset_id=$1",
                &[&dataset],
            )
            .await
            .unwrap()
            .get::<_, i64>(0)
    };
    let before = drafts().await;
    client
        .batch_execute(
            "ALTER TABLE erweb.audit ADD CONSTRAINT reject_test_staff_event
             CHECK (action <> 'impersonated.mutation') NOT VALID;",
        )
        .await
        .unwrap();
    assert!(
        json_post(&web, "drafts", "admin", &review)
            .await
            .0
            .is_server_error()
    );
    assert_eq!(drafts().await, before);
    client
        .batch_execute("ALTER TABLE erweb.audit DROP CONSTRAINT reject_test_staff_event")
        .await
        .unwrap();

    let (saved, draft) = json_post(&web, "drafts", "admin", &review).await;
    assert_eq!(saved, StatusCode::CREATED, "{draft}");
    assert_eq!(
        json_post(&web, "drafts", "admin", &review).await,
        (StatusCode::OK, draft)
    );
    assert_eq!(drafts().await, before + 1);
    let mut columns = vec!["row_id", "change_time"];
    columns.extend(attributes.iter().copied());
    let csv = format!(
        "{}\nr1,2026-12-01{}\n",
        columns.join(","),
        ",x".repeat(attributes.len())
    );
    let upload_type = "multipart/form-data; boundary=audit";
    let activation = |csv| {
        post(
            &web,
            "activations",
            "admin",
            upload_type,
            upload(&review, csv),
        )
    };
    let accepted = activation(&csv).await;
    assert_eq!(accepted.0, StatusCode::ACCEPTED, "{accepted:?}");
    assert_eq!(accepted, activation(&csv).await);
    assert_eq!(
        activation(&csv.replace("r1,", "r2,")).await.0,
        StatusCode::CONFLICT
    );
    let active = client
        .query_one(
            "SELECT count(*) FROM public.source_activations WHERE dataset_id=$1",
            &[&dataset],
        )
        .await
        .unwrap()
        .get::<_, i64>(0);
    assert_eq!(active, 1);

    let audit = client
        .query(
            "SELECT user_id, acting_org, acting_role, session_id, trace_id, detail, impersonating
             FROM erweb.audit WHERE action='impersonated.mutation' ORDER BY detail->>'path', id",
            &[],
        )
        .await
        .unwrap();
    let expected = [
        ("source-activations", "admin"),
        ("source-activations", "admin"),
        ("source-analysis", "steward"),
        ("source-drafts", "admin"),
        ("source-drafts", "admin"),
        ("source-mapping", "steward"),
    ];
    assert_eq!(audit.len(), expected.len());
    for (row, (path, role)) in audit.iter().zip(expected) {
        assert_eq!(row.get::<_, String>("user_id"), "staff");
        assert_eq!(row.get::<_, String>("acting_org"), "acme");
        assert_eq!(row.get::<_, String>("acting_role"), role);
        assert_eq!(row.get::<_, String>("session_id"), role);
        assert_eq!(row.get::<_, String>("trace_id"), TRACE_ID);
        assert!(row.get::<_, bool>("impersonating"));
        assert_eq!(
            row.get::<_, Value>("detail"),
            json!({"method":"POST","path":format!("/v1/orgs/acme/datasets/default/{path}")}),
        );
    }
}
