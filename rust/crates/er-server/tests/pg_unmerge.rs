//! Unmerge over Postgres + a real DuckLake (gated on BOTH `ER_TEST_PG_DSN` and
//! `DEDUPE_E2E_DUCKLAKE=1`): peel a member off a resolved entity through the HTTP
//! surface → stage a `never` rule → drain it into the lake → re-reconcile and
//! confirm the member actually split off. Plus the S4.4.1 contradiction precheck:
//! an `always` rule that forces the pair together refuses the unmerge with 409.
//! Run with e.g.
//!   ER_TEST_PG_DSN='...' DEDUPE_E2E_DUCKLAKE=1 \
//!     cargo test -p er-server --test pg_unmerge
//!
//! The two scenarios share one DB, so they live in a SINGLE test (distinct orgs +
//! lakes) rather than racing the global schema reset across parallel threads.

use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ORIGIN: &str = "https://example.test";

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const NICKNAMES: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");

fn repo_fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

fn op(method: &str, uri: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .unwrap()
}

async fn browser_split(
    app: &axum::Router,
    token: &str,
    org: &str,
    entity: &str,
    phase: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let request = Request::post(format!(
        "/internal/web/orgs/{org}/datasets/default/entities/{entity}/split/{phase}"
    ))
    .header(header::AUTHORIZATION, format!("Session {token}"))
    .header(header::CONTENT_TYPE, "application/json")
    .body(Body::from(body.to_string()))
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    (response.status(), json_body(response).await)
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Build a fresh per-org lake under a temp dir and run base_10 through it.
fn populate_lake(tag: &str) -> (PathBuf, String, String) {
    let tmp = std::env::temp_dir().join(format!("er_unmerge_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();

    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    let config = er_config::load_config_str(TEST_YAML).unwrap();
    let lexicon: Vec<(String, String)> = NICKNAMES
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (a, b) = l.split_once(',').unwrap();
            (a.to_string(), b.to_string())
        })
        .collect();
    let deliveries: Vec<(String, String)> = ["crm", "billing", "webforms"]
        .iter()
        .map(|s| {
            (
                (*s).to_string(),
                std::fs::read_to_string(repo_fixture(&format!("base_10/base/{s}.csv"))).unwrap(),
            )
        })
        .collect();
    let model_json = std::fs::read_to_string(repo_fixture("model_test_v1.json")).unwrap();
    let tf_csv = repo_fixture("model_test_v1.tf.csv");
    let model = er_cli::MatchModel {
        settings_json: &model_json,
        tf_csv_path: std::path::Path::new(&tf_csv),
        model_version: "v0001",
        tf_snapshot_id: "01JWMDTFSNAP00000000000001",
    };
    let inputs = er_cli::PipelineInputs {
        mode: "full",
        rebuild_reason: None,
        segment: None,
        lexicon: &lexicon,
        ignore_words: &[],
        deliveries: &deliveries,
        model: &model,
        run_id: "01UNMERGERUN0000000000000000",
        ingested_at: "2026-01-01 00:00:00",
        scored_at: "2026-01-02 00:00:00",
        run_at: "2026-01-03 00:00:00",
    };
    er_cli::run_all(&session, &config, &inputs).unwrap();
    (tmp, catalog, data_path)
}

async fn create_org(app: &axum::Router, name: &str, catalog: &str, data_path: &str) {
    let create = serde_json::json!({
        "name": name,
        "config_path": format!("/configs/{name}.yaml"),
        "env": { "ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": data_path },
    });
    let resp = app
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(create.to_string())))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
}

/// entity_id of a record_key in the current membership.
fn entity_of(session: &dedupe_core::Session, record_key: &str) -> Option<String> {
    session
        .query_strings(&format!(
            "select entity_id from {} where record_key = '{}'",
            er_cli::ENTITY_MEMBERSHIP,
            record_key.replace('\'', "''")
        ))
        .unwrap()
        .into_iter()
        .next()
        .map(|r| r[0].clone())
}

/// The members (record_keys) of the first duplicate group with >= 2 members.
async fn first_duplicate_group(app: &axum::Router, org: &str) -> Vec<String> {
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            &format!("/v1/orgs/{org}/datasets/default/duplicates"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    let group = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["members"].as_array().is_some_and(|m| m.len() >= 2))
        .expect("a duplicate group with >= 2 members");
    group["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn unmerge_splits_and_respects_contradictions() {
    let Some(db) = common::fresh_db("unmerge").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping unmerge e2e (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    for user in ["steward", "viewer"] {
        client.execute(
            "INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ($1,$1,$1,false)",
            &[&user],
        ).await.unwrap();
        client.execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES ($1,$1,$2,now()+interval '1 hour')",
            &[&user, &pg::hash_secret(user)],
        ).await.unwrap();
    }
    client.batch_execute(
        "INSERT INTO erweb.org_members (user_id,org,role) VALUES
         ('steward','split','steward'), ('steward','conflict','steward'), ('viewer','split','viewer')",
    ).await.unwrap();

    let state = AppState::with_pg("op-secret".to_string(), dsn);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let web = browser(state.clone(), dir.path(), false);
    let app = app(state);
    let config = er_config::load_config_str(TEST_YAML).unwrap();

    // Two independent orgs so the scenarios don't perturb each other's lake.
    let (tmp_a, cat_a, data_a) = populate_lake("split");
    let (tmp_b, cat_b, data_b) = populate_lake("conflict");
    create_org(&app, "split", &cat_a, &data_a).await;
    create_org(&app, "conflict", &cat_b, &data_b).await;

    // --- Scenario A: peel a member and confirm the reconcile splits it off. ---
    let members = first_duplicate_group(&app, "split").await;
    let representative = members[0].clone();
    let peeled = members.last().unwrap().clone();
    let entity_id = entity_of(
        &er_cli::open_lake(&cat_a, &data_a).unwrap(),
        &representative,
    )
    .unwrap();

    let selection = serde_json::json!({ "records": [peeled] });
    for (token, org, expected) in [
        ("invalid", "split", StatusCode::UNAUTHORIZED),
        ("viewer", "split", StatusCode::FORBIDDEN),
        ("viewer", "conflict", StatusCode::NOT_FOUND),
    ] {
        let (status, _) =
            browser_split(&app, token, org, &entity_id, "preview", selection.clone()).await;
        assert_eq!(status, expected);
    }
    let (status, _) = browser_split(
        &app,
        "steward",
        "split",
        &entity_id,
        "preview",
        serde_json::json!({ "records": members }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, preview) =
        browser_split(&app, "steward", "split", &entity_id, "preview", selection).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["records"], serde_json::json!([peeled]));
    assert_eq!(preview["representative"], representative);
    assert_eq!(preview["remaining"], members.len() - 1);

    let mut outdated = preview.clone();
    outdated["remaining"] = serde_json::json!(members.len());
    let (status, _) =
        browser_split(&app, "steward", "split", &entity_id, "confirm", outdated).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let dataset_id = common::default_dataset(&client, "split").await;
    assert_eq!(pg::pending_count(&client, &dataset_id).await.unwrap(), 0);
    let jobs: i64 = client
        .query_one(
            "SELECT count(*) FROM public.jobs WHERE dataset_id = $1 AND kind = 'apply_corrections'",
            &[&dataset_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        jobs, 0,
        "preview and refusal leave the corrections queue unchanged"
    );

    let body = confirm_signed_split(&web, &client, &dataset_id, &entity_id, &preview).await;
    assert_eq!(body["status"], "applied");
    assert_eq!(body["pairs"], 1);
    assert!(body["apply_job"].as_str().is_some());

    let pending = pg::pending_actions(&client, &common::default_dataset(&client, "split").await)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1, "one never-rule staged");
    {
        let session = er_cli::open_lake(&cat_a, &data_a).unwrap();
        for staged in &pending {
            er_cli::apply_staged_action(
                &session,
                &staged.id,
                &staged.action,
                "2026-02-01 00:00:00",
            )
            .unwrap();
            pg::mark_action_applied(&client, &staged.id).await.unwrap();
        }
        let report = er_cli::run_reconcile(
            &session,
            &config,
            "01UNMERGERECON00000000000000",
            "2026-02-02 00:00:00",
        )
        .unwrap();
        // The run page's "N links cut to keep 'never' pairs apart" (#1526):
        // separating the peeled record took at least one link.
        assert!(
            report.links_cut >= 1,
            "the unmerge's never-rule cut no link: {report:?}"
        );
        assert_eq!(report.never_unsatisfiable, 0, "{report:?}");
    }
    {
        let session = er_cli::open_lake(&cat_a, &data_a).unwrap();
        let rep_entity = entity_of(&session, &representative).expect("rep still placed");
        let peeled_entity = entity_of(&session, &peeled).expect("peeled still placed");
        assert_ne!(
            rep_entity, peeled_entity,
            "the never-rule the unmerge wrote separated {peeled} from {representative}"
        );
    }

    let (status, replayed) =
        browser_split(&app, "steward", "split", &entity_id, "confirm", preview).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        replayed, body,
        "the previous site recovers the original receipt after reconcile"
    );
    assert_eq!(pg::pending_count(&client, &dataset_id).await.unwrap(), 0);

    // --- Scenario B: an always-rule forbids the split (contradiction → 409). ---
    let members = first_duplicate_group(&app, "conflict").await;
    let keep = members[0].clone();
    let peel = members[1].clone();
    let entity_id = entity_of(&er_cli::open_lake(&cat_b, &data_b).unwrap(), &keep).unwrap();

    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/conflict/datasets/default/assertions",
            Body::from(serde_json::json!({ "kind": "always", "a": keep, "b": peel }).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let pending = pg::pending_actions(&client, &common::default_dataset(&client, "conflict").await)
        .await
        .unwrap();
    {
        let session = er_cli::open_lake(&cat_b, &data_b).unwrap();
        for staged in &pending {
            er_cli::apply_staged_action(
                &session,
                &staged.id,
                &staged.action,
                "2026-02-01 00:00:00",
            )
            .unwrap();
            pg::mark_action_applied(&client, &staged.id).await.unwrap();
        }
    }

    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            &format!("/v1/orgs/conflict/datasets/default/golden-records/{entity_id}/unmerge"),
            Body::from(serde_json::json!({ "records": [peel] }).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    let (status, _) = browser_split(
        &app,
        "steward",
        "conflict",
        &entity_id,
        "preview",
        serde_json::json!({ "records": [peel] }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let legacy_path =
        format!("/api/orgs/conflict/datasets/default/golden-records/{entity_id}/unmerge");
    let (status, problem) = call(
        &web,
        Method::POST,
        &legacy_path,
        Some("steward"),
        Some(ORIGIN),
        serde_json::json!({ "records": [peel], "apply_now": false }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(problem["message"].as_str().unwrap().contains("always-rule"));
    // The refused unmerge staged nothing new.
    assert_eq!(
        pg::pending_count(&client, &common::default_dataset(&client, "conflict").await)
            .await
            .unwrap(),
        0
    );

    // --- Scenario C: the contradictions read flags the unsatisfiable pair. ---
    // Add a `never` over the always-locked pair and drain it; now the ledger has
    // always(keep,peel) + never(keep,peel) = a CONTRADICTION-1.
    let resp = app
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/conflict/datasets/default/assertions",
            Body::from(serde_json::json!({ "kind": "never", "a": keep, "b": peel }).to_string()),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    {
        let session = er_cli::open_lake(&cat_b, &data_b).unwrap();
        for staged in
            &pg::pending_actions(&client, &common::default_dataset(&client, "conflict").await)
                .await
                .unwrap()
        {
            er_cli::apply_staged_action(
                &session,
                &staged.id,
                &staged.action,
                "2026-02-02 00:00:00",
            )
            .unwrap();
            pg::mark_action_applied(&client, &staged.id).await.unwrap();
        }
    }
    // Read it via the BFF's `assertions:contradictions` spelling (exercises the
    // :action path normalizer end to end).
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            "/v1/orgs/conflict/datasets/default/assertions:contradictions",
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = json_body(resp).await;
    let findings = body["contradictions"]
        .as_array()
        .expect("contradictions array");
    assert_eq!(
        findings.len(),
        1,
        "the always+never pair is one contradiction"
    );
    let (lo, hi) = if keep <= peel {
        (&keep, &peel)
    } else {
        (&peel, &keep)
    };
    assert_eq!(findings[0]["rec_a_key"], *lo);
    assert_eq!(findings[0]["rec_b_key"], *hi);
    assert!(
        findings[0]["component"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m == &serde_json::json!(keep)),
        "the component names the glued records"
    );

    let _ = std::fs::remove_dir_all(&tmp_a);
    let _ = std::fs::remove_dir_all(&tmp_b);
}

async fn confirm_signed_split(
    web: &axum::Router,
    client: &tokio_postgres::Client,
    dataset_id: &str,
    entity_id: &str,
    preview: &serde_json::Value,
) -> serde_json::Value {
    let confirm =
        format!("/api/orgs/split/datasets/default/golden-records/{entity_id}/split/confirm");
    assert_eq!(preview["version"].as_str().unwrap().len(), 64);
    assert_eq!(
        call(
            web,
            Method::POST,
            &confirm,
            Some("steward"),
            None,
            preview.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            web,
            Method::POST,
            &confirm,
            Some("viewer"),
            Some(ORIGIN),
            preview.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let mut wrong_snapshot = preview.clone();
    wrong_snapshot["version"] = serde_json::Value::String("0".repeat(64));
    assert_eq!(
        call(
            web,
            Method::POST,
            &confirm,
            Some("steward"),
            Some(ORIGIN),
            wrong_snapshot
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    client.batch_execute(
        "INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES ('staff','staff@example.test','Staff',true);
         CREATE FUNCTION erweb.refuse_split_audit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture split audit refusal'; END; $$;
         CREATE TRIGGER refuse_split_audit BEFORE INSERT ON erweb.audit FOR EACH ROW
         WHEN (NEW.action='impersonated.mutation') EXECUTE FUNCTION erweb.refuse_split_audit();",
    ).await.unwrap();
    client.execute(
        "INSERT INTO erweb.sessions
         (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
         VALUES ('staff-session','staff',$1,now()+interval '1 hour','split','steward',now()+interval '30 minutes');",
        &[&pg::hash_secret("staff")],
    ).await.unwrap();
    let (failed, _) = call(
        web,
        Method::POST,
        &confirm,
        Some("staff"),
        Some(ORIGIN),
        preview.clone(),
    )
    .await;
    assert_eq!(failed, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(pg::pending_count(client, dataset_id).await.unwrap(), 0);
    assert!(
        client
            .query_opt(
                "SELECT id FROM public.jobs WHERE dataset_id=$1 AND kind='apply_corrections'",
                &[&dataset_id]
            )
            .await
            .unwrap()
            .is_none()
    );
    client
        .batch_execute("DROP TRIGGER refuse_split_audit ON erweb.audit")
        .await
        .unwrap();

    let mut legacy = preview.clone();
    legacy.as_object_mut().unwrap().remove("version");
    let (status, first) = call(
        web,
        Method::POST,
        &confirm,
        Some("staff"),
        Some(ORIGIN),
        legacy,
    )
    .await;
    let replay = call(
        web,
        Method::POST,
        &confirm,
        Some("staff"),
        Some(ORIGIN),
        preview.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay, (StatusCode::OK, first.clone()));
    let audit = client.query_one(
        "SELECT session_id, detail FROM erweb.audit WHERE action='impersonated.mutation' AND user_id='staff'",
        &[],
    ).await.unwrap();
    assert_eq!(audit.get::<_, String>(0), "staff-session");
    assert_eq!(
        audit.get::<_, serde_json::Value>(1)["path"],
        format!("/internal/web/orgs/split/datasets/default/entities/{entity_id}/split/confirm")
    );
    first
}
