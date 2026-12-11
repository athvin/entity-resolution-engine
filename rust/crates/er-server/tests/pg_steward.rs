//! Steward write staging over the real Postgres backend (behind `ER_TEST_PG_DSN`):
//! assertion create/retract stage actions (the writer-lock-held path — the
//! immediate apply needs the postgres-catalog advisory lock, which is
//! infra-bound), `apply_now` enqueues the drain job, `/staged` counts pending,
//! and the active-org + role guards. Run with e.g.
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!     cargo test -p er-server --test pg_steward

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

fn req(method: &str, uri: &str, bearer: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn pending(app: &axum::Router) -> i64 {
    let resp = app
        .clone()
        .oneshot(req(
            "GET",
            "/v1/orgs/acme/datasets/default/staged",
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    json_body(resp).await["pending_count"].as_i64().unwrap()
}

#[tokio::test]
async fn steward_actions_stage_and_guard() {
    let Some(db) = common::fresh_db("steward").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/configs/acme.yaml")
        .await
        .unwrap();
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    assert_eq!(pending(&app).await, 0, "nothing staged yet");

    // stage an always assertion -> 201 staged.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            "op-secret",
            Body::from(r#"{"kind":"always","a":"crm:C001","b":"webforms:W006"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let staged = json_body(resp).await;
    assert_eq!(staged["status"], "staged");
    assert!(staged["action_id"].as_str().is_some());
    assert_eq!(pending(&app).await, 1);

    // bad kind -> 422.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            "op-secret",
            Body::from(r#"{"kind":"maybe","a":"x","b":"y"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // apply_now also enqueues the incremental drain job.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            "op-secret",
            Body::from(r#"{"kind":"never","a":"crm:C003","b":"billing:B003","apply_now":true}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert!(json_body(resp).await["apply_job"].as_str().is_some());
    assert_eq!(pending(&app).await, 2);

    // retract stages a retract action.
    let resp = app
        .clone()
        .oneshot(req(
            "DELETE",
            "/v1/orgs/acme/datasets/default/assertions/some-assertion-id",
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["status"], "staged");
    assert_eq!(pending(&app).await, 3);

    // the staged actions were audited.
    let resp = app
        .clone()
        .oneshot(req("GET", "/v1/audit", "op-secret", Body::empty()))
        .await
        .unwrap();
    let actions: Vec<String> = json_body(resp)
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["action"].as_str().map(str::to_string))
        .collect();
    assert!(actions.iter().any(|a| a == "steward.add_assertion"));
    assert!(actions.iter().any(|a| a == "steward.retract_assertion"));

    // resolve a review (stages a resolve_review action).
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/reviews/gray_band:crm:C001:webforms:W006/resolve",
            "op-secret",
            Body::from(r#"{"resolution":"match"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(json_body(resp).await["status"], "staged");
    assert_eq!(pending(&app).await, 4);

    // bad resolution -> 422.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/reviews/some-id/resolve",
            "op-secret",
            Body::from(r#"{"resolution":"perhaps"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // bulk-resolve stages one action per item.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/reviews/bulk-resolve",
            "op-secret",
            Body::from(
                r#"{"items":[{"review_id":"r1","resolution":"dismiss"},{"review_id":"r2","resolution":"no_match"}]}"#,
            ),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        json_body(resp).await["action_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(pending(&app).await, 6);

    // empty bulk -> 422.
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/reviews/bulk-resolve",
            "op-secret",
            Body::from(r#"{"items":[]}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // a viewer key cannot stage (steward required).
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/api-keys",
            "op-secret",
            Body::from(r#"{"role":"viewer"}"#),
        ))
        .await
        .unwrap();
    let viewer_key = json_body(resp).await["key"].as_str().unwrap().to_string();
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            &viewer_key,
            Body::from(r#"{"kind":"always","a":"x","b":"y"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    // steward actions are refused on a non-active org (409).
    let resp = app
        .clone()
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/suspend",
            "op-secret",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = app
        .oneshot(req(
            "POST",
            "/v1/orgs/acme/datasets/default/assertions",
            "op-secret",
            Body::from(r#"{"kind":"always","a":"x","b":"y"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    signed_record_corrections_commit_actions_receipt_and_staff_audit_together().await;
}

async fn signed_record_corrections_commit_actions_receipt_and_staff_audit_together() {
    let Some(db) = common::fresh_db("browser_record_corrections").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client.batch_execute(
        "INSERT INTO public.orgs (id,name,config_path,state) VALUES ('org-id','acme','/fixture/acme','active');
         INSERT INTO public.datasets (id,org_id,name,config_path,state) VALUES ('dataset-id','org-id','default','/fixture/acme','active');
         INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ('staff','staff@example.test','Staff',true),('viewer','viewer@example.test','Viewer',false);
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('viewer','acme','viewer');
         CREATE FUNCTION erweb.refuse_correction_audit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture correction audit refusal'; END; $$;
         CREATE TRIGGER refuse_correction_audit BEFORE INSERT ON erweb.audit FOR EACH ROW
         WHEN (NEW.action='impersonated.mutation') EXECUTE FUNCTION erweb.refuse_correction_audit();",
    ).await.unwrap();
    client.execute(
        "INSERT INTO erweb.sessions
         (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
         VALUES ('staff-session','staff',$1,now()+interval '1 hour','acme','steward',now()+interval '30 minutes'),
                ('viewer-session','viewer',$2,now()+interval '1 hour',NULL,NULL,NULL);",
        &[&pg::hash_secret("staff"), &pg::hash_secret("viewer")],
    ).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let state = AppState::with_pg("fixture-operator".into(), db.dsn().into());
    let web = browser(state, dir.path(), false);
    let origin = Some("https://example.test");
    let path = "/api/orgs/acme/datasets/default/records/verify";
    let request =
        json!({"record_keys":["crm:A1","crm:A2","crm:A1"],"attribute":"email","apply_now":false});
    for (actor, origin, expected) in [
        ("staff", None, StatusCode::FORBIDDEN),
        ("viewer", origin, StatusCode::FORBIDDEN),
        ("staff", origin, StatusCode::BAD_GATEWAY),
    ] {
        assert_eq!(
            call(
                &web,
                Method::POST,
                path,
                Some(actor),
                origin,
                request.clone()
            )
            .await
            .0,
            expected
        );
    }
    assert_eq!(pg::pending_count(&client, "dataset-id").await.unwrap(), 0);
    assert!(client.query_opt("SELECT id FROM public.jobs WHERE dataset_id='dataset-id' AND kind='apply_corrections'", &[]).await.unwrap().is_none());
    client
        .batch_execute("DROP TRIGGER refuse_correction_audit ON erweb.audit")
        .await
        .unwrap();

    let (status, receipt) = call(&web, Method::POST, path, Some("staff"), origin, request).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(receipt["count"], 2);
    assert_eq!(receipt["action_ids"].as_array().unwrap().len(), 2);
    assert_eq!(receipt["action_id"], receipt["action_ids"][0]);
    let job = client
        .query_one(
            "SELECT id FROM public.jobs WHERE dataset_id='dataset-id' AND kind='apply_corrections'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(receipt["apply_job"], job.get::<_, String>(0));
    let actions = pg::pending_actions(&client, "dataset-id").await.unwrap();
    assert_eq!(actions.len(), 2);
    assert!(
        actions
            .iter()
            .all(|action| action.action["type"] == "verify_record"
                && action.action["attribute"] == "email")
    );
    let audit = client
        .query_one(
            "SELECT detail, session_id FROM erweb.audit WHERE action='impersonated.mutation'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        audit.get::<_, Value>(0)["path"],
        "/v1/orgs/acme/datasets/default/records/verify"
    );
    assert_eq!(audit.get::<_, String>(1), "staff-session");
}
