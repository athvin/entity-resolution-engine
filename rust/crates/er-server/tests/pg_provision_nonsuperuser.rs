//! Postgres-mode provisioning and the org purge (#1833), with a maintenance
//! role that is NOT a superuser: the only kind a managed Postgres offers.
//!
//! On Aurora no role is a superuser, and the provisioning maintenance DSN logs
//! in as `er_provisioner`, `LOGIN CREATEDB CREATEROLE`. Every other test here
//! provisions as the test server's superuser, so nothing noticed that
//! `create_tenant_catalog` needed one: its `ALTER ROLE … NOSUPERUSER` is
//! refused with 42501 for anyone else, and every self-serve provision on dev
//! failed at that step. The purge had the same blind spot: `DROP DATABASE …
//! WITH (FORCE)` may end only the sessions of a role whose privileges the
//! caller holds, and a `CREATEROLE` creator does not hold its roles'.
//!
//! So this file makes such a role itself, as the test server's superuser, and
//! hands only that role to the provisioning profile:
//!
//! 1. the `provision` job settles `succeeded` and the org is `active`; the
//!    tenant's role can log in and do nothing else; its database belongs to
//!    the maintenance role;
//! 2. with a session open as the tenant's role on its catalog, the org purge
//!    settles `succeeded`, ends that session, and leaves neither the role nor
//!    the database behind.
//!
//! The roles are fixed names, reclaimed at the start of a run as
//! `common::fresh_db` reclaims its database, so a failed run leaves them to
//! inspect. Gated on `ER_TEST_PG_DSN` + `DEDUPE_E2E_DUCKLAKE=1` (the provision
//! job attaches the tenant's DuckLake catalog); the server must be Postgres
//! 16+, which CI's `postgres:16-alpine` is. Run with:
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!   DEDUPE_E2E_DUCKLAKE=1 cargo test -p er-server --test main pg_provision_nonsuperuser
//!
//! ONE `#[tokio::test]` with sequential phases (`pg_serial.rs`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile, catalog_connection_dsn, tenant_database};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness::Harness;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const LEXICON: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");
/// The tenant. Its catalog database and role are `er_t_nonsuper`.
const ORG: &str = "nonsuper";
/// The maintenance role, made the way Aurora's `er_provisioner` is.
const PROVISIONER: &str = "er_provisioner_1833";

fn repo_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
}

fn op(method: &str, uri: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The test server as a `postgresql://` URI logging in as `user`, pointed at
/// `dbname`: the shape a deployed `ER_PROVISION_MAINT_DSN` has. Host and port
/// come from `ER_TEST_PG_DSN`, which is libpq keyword form. `user` and
/// `password` are a bare identifier and hex, so they need no percent-encoding.
fn maintenance_uri(keyword_dsn: &str, user: &str, password: &str, dbname: &str) -> String {
    let kv: BTreeMap<&str, &str> = keyword_dsn
        .split_whitespace()
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let host = kv.get("host").copied().unwrap_or("localhost");
    let port = kv.get("port").copied().unwrap_or("5432");
    format!("postgresql://{user}:{password}@{host}:{port}/{dbname}?sslmode=disable")
}

/// Everything this file makes on the server, as its superuser: the tenant's
/// database (owned by the maintenance role, so it goes first), the tenant's
/// role, then the maintenance role. One statement per call: `DROP DATABASE`
/// refuses to run inside the implicit transaction a multi-statement batch is.
async fn drop_leftovers(admin: &tokio_postgres::Client, tenant: &str) {
    for sql in [
        format!("DROP DATABASE IF EXISTS {tenant} WITH (FORCE)"),
        format!("DROP ROLE IF EXISTS {tenant}"),
        format!("DROP ROLE IF EXISTS {PROVISIONER}"),
    ] {
        admin
            .batch_execute(&sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e:?}"));
    }
}

/// Every task row of a job, for an assertion message: "failed" alone never
/// says which statement Postgres refused.
async fn task_rows(
    client: &tokio_postgres::Client,
    org_id: &str,
    job_id: &str,
) -> Vec<(String, String, Option<String>)> {
    er_entities::task_instance::read::by_job(client, org_id, job_id)
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.task_id, r.state, r.error_detail))
        .collect()
}

#[tokio::test]
async fn a_non_superuser_maintenance_role_provisions_and_purges_a_tenant() {
    let Some(db) = common::fresh_db("provision_nonsuper").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!(
            "skipping the non-superuser provisioning proof (set DEDUPE_E2E_DUCKLAKE=1 to run)"
        );
        return;
    }
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let admin_dsn = std::env::var("ER_TEST_PG_DSN").expect("fresh_db returned a database");
    let admin = pg::connect(&admin_dsn).await.unwrap();
    // A CREATEROLE role's ADMIN OPTION on the roles it creates, and `GRANT …
    // WITH INHERIT`, are both Postgres 16.
    let version: i32 = admin
        .query_one("SELECT current_setting('server_version_num')::int", &[])
        .await
        .unwrap()
        .get(0);
    assert!(
        version >= 160_000,
        "this proof needs Postgres 16+, the server is {version}"
    );
    let tenant_db = tenant_database(ORG);
    drop_leftovers(&admin, &tenant_db).await;

    // The maintenance role, and a check that it really is not a superuser: a
    // probe that provisioned as one would pass against the unfixed code.
    let password = er_server::provision::new_role_password();
    admin
        .batch_execute(&format!(
            "CREATE ROLE {PROVISIONER} LOGIN CREATEDB CREATEROLE PASSWORD '{password}'"
        ))
        .await
        .unwrap();
    let row = admin
        .query_one(
            "SELECT rolsuper, rolcreatedb, rolcreaterole FROM pg_roles WHERE rolname = $1",
            &[&PROVISIONER],
        )
        .await
        .unwrap();
    assert_eq!(
        (
            row.get::<_, bool>(0),
            row.get::<_, bool>(1),
            row.get::<_, bool>(2)
        ),
        (false, true, true),
        "the maintenance role is CREATEDB CREATEROLE and not a superuser"
    );

    let root = std::env::temp_dir().join(format!("er_provision_nonsuper_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, TEST_YAML).unwrap();
    let lexicon = root.join("lexicon.csv");
    std::fs::write(&lexicon, LEXICON).unwrap();
    // A COPY: `train` appends its snapshot to the file it is pointed at.
    let tf = root.join("model_test_v1.tf.csv");
    std::fs::copy(repo_fixture("model_test_v1.tf.csv"), &tf).unwrap();
    let env_extra = serde_json::json!({
        "ER_DUCKDB_THREADS": "2",
        "ER_MODEL_PATH": repo_fixture("model_test_v1.json").to_string_lossy(),
        "ER_TF_PATH": tf.to_string_lossy(),
        "ER_LEXICON_PATH": lexicon.to_string_lossy(),
        "ER_MODEL_VERSION": "v0001",
        "ER_TF_SNAPSHOT_ID": "01JWMDTFSNAP00000000000001",
    });
    let profile = Profile {
        mode: Mode::Postgres,
        root: root.clone(),
        config_template: template.clone(),
        account_config_template: None,
        maint_dsn: Some(maintenance_uri(
            &admin_dsn,
            PROVISIONER,
            &password,
            db.name(),
        )),
        data_template: Some(format!("{}/lakes/{{org}}/", root.display())),
        env_extra: env_extra.as_object().unwrap().clone(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };

    // ---- phase 1: the provision job reaches `active` ------------------------
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile.clone())))
        .with_purge_grace_seconds(0));
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", &format!(r#"{{"name":"{ORG}"}}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let org = pg::get_org(&client, ORG).await.unwrap().unwrap();
    let queued = pg::list_jobs(&client, &org.id)
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.kind == "provision")
        .expect("the provision job is queued");
    let mut harness = Harness::start_with_profile(&dsn, root.clone(), Ok(Some(profile))).await;
    let settled = harness
        .run_to_settlement(&client, &org.id, &queued.id)
        .await;
    assert_eq!(
        settled,
        "succeeded",
        "the provision job settled {settled:?}: {:?}",
        task_rows(&client, &org.id, &queued.id).await
    );
    let org = pg::get_org(&client, ORG).await.unwrap().unwrap();
    assert_eq!(org.state, "active", "provisioning promotes the org");

    // The tenant's login, made by the non-superuser, can do nothing but log in.
    let row = admin
        .query_one(
            "SELECT rolsuper, rolcreatedb, rolcreaterole, rolcanlogin \
             FROM pg_roles WHERE rolname = $1",
            &[&tenant_db],
        )
        .await
        .expect("the provision job created the tenant's role");
    assert_eq!(
        (
            row.get::<_, bool>(0),
            row.get::<_, bool>(1),
            row.get::<_, bool>(2),
            row.get::<_, bool>(3)
        ),
        (false, false, false, true),
        "the tenant's role is LOGIN and not SUPERUSER, CREATEDB or CREATEROLE"
    );
    let owner: String = admin
        .query_one(
            "SELECT pg_get_userbyid(datdba)::text FROM pg_database WHERE datname = $1",
            &[&tenant_db],
        )
        .await
        .expect("the provision job created the tenant's database")
        .get(0);
    assert_eq!(
        owner, PROVISIONER,
        "the maintenance role owns the tenant's database"
    );

    // ---- phase 2: the org purge, past a session the tenant left open ---------
    //
    // `DROP DATABASE … WITH (FORCE)` has to end this session, and a
    // non-superuser may end only the sessions of a role whose privileges it
    // holds. The credential is exactly the one a task pod gets.
    let (pod_env, _) = pg::lake_env_for_job(&client, &org, None)
        .await
        .unwrap()
        .expect("the tenant's lake env");
    let catalog = pod_env["ER_LAKE_CATALOG"].as_str().unwrap().to_string();
    let held = pg::connect(catalog_connection_dsn(&catalog))
        .await
        .expect("the tenant's catalog credential opens its catalog database");
    held.simple_query("SELECT 1")
        .await
        .expect("the tenant's session is live before the purge");

    let resp = router
        .clone()
        .oneshot(op("DELETE", &format!("/v1/orgs/{ORG}"), ""))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let purge = json_body(resp).await["job_id"].as_str().unwrap().to_owned();
    let settled = harness.run_to_settlement(&client, &org.id, &purge).await;
    assert_eq!(
        settled,
        "succeeded",
        "the org purge settled {settled:?}: {:?}",
        task_rows(&client, &org.id, &purge).await
    );
    assert!(
        held.simple_query("SELECT 1").await.is_err(),
        "the purge ended the tenant's open session"
    );
    let left: i64 = admin
        .query_one(
            "SELECT (SELECT count(*) FROM pg_roles WHERE rolname = $1) \
                  + (SELECT count(*) FROM pg_database WHERE datname = $1)",
            &[&tenant_db],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(left, 0, "the purge dropped {tenant_db}'s role and database");

    drop_leftovers(&admin, &tenant_db).await;
    let _ = std::fs::remove_dir_all(&root);
}
