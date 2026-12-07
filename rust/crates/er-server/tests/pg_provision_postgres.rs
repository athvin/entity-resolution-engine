//! Postgres-mode provisioning (#1796) over a real Postgres, behind
//! `ER_TEST_PG_DSN`, with the lake phases behind `DEDUPE_E2E_DUCKLAKE=1`: a
//! tenant provisioned with `ER_PROVISION_MODE=postgres` gets a lake catalog
//! DuckLake can attach, its `provision` job builds that lake in the tenant's
//! own database, and a `run_all_full` completes over it.
//!
//! Until #1796 the mode could not be switched on. The plan re-pointed the
//! maintenance DSN at the tenant database and wrote it as a bare
//! `postgresql://…` URI, which DuckLake opens as a FILE PATH: the provision
//! job's lake step failed and no Postgres-mode tenant ever came up.
//! `pg_provision.rs` covers local mode; this file is its Postgres twin.
//!
//! The maintenance DSN here is a URI with a query (`?sslmode=disable`), the
//! shape a deployed profile has (`?sslmode=verify-full&sslrootcert=…` against
//! Aurora). So the run also proves that one variable serves both clients: the
//! maintenance connection (tokio-postgres, `CREATE DATABASE`) and the tenant's
//! catalog (DuckDB's libpq), with the query reaching both.
//!
//! The test creates `er_t_pgmode` on the test server, dropping it at the start
//! (a failed run's leftover) and again at the end. Run with:
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!   DEDUPE_E2E_DUCKLAKE=1 cargo test -p er-server --test main pg_provision_postgres
//!
//! ONE `#[tokio::test]` with sequential phases (`pg_serial.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile, tenant_database};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
const LEXICON: &str = include_str!("../../er-cli/tests/fixtures/nickname_variants.csv");
/// The tenant. Its catalog database is `er_t_pgmode`, which must differ from
/// this file's own control-plane database (`er_t_provision_pg`).
const ORG: &str = "pgmode";
/// A second tenant, for the isolation phase (#1815).
const OTHER: &str = "pgmode2";
/// What a tenant's catalog credential must NOT be able to create.
const ESCAPE_DB: &str = "er_t_pgmode_escape";

fn repo_fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/static")
        .join(rel)
}

fn op(method: &str, uri: &str, body: &str) -> Request<Body> {
    as_bearer(method, uri, "op-secret", body)
}

fn as_bearer(method: &str, uri: &str, token: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn tenant_schema_exists(tenant: &tokio_postgres::Client, schema: &str) -> bool {
    tenant
        .query_opt(
            "SELECT 1 FROM information_schema.schemata WHERE schema_name = $1",
            &[&schema],
        )
        .await
        .unwrap()
        .is_some()
}

async fn json_body(resp: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Percent-encode a URI userinfo component (RFC 3986 unreserved kept).
fn userinfo(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The test server as a `postgresql://` URI pointed at `dbname`: the shape a
/// deployed `ER_PROVISION_MAINT_DSN` has. `ER_TEST_PG_DSN` is libpq keyword
/// form (`common::with_dbname` insists on it), so the URI is rebuilt from its
/// keywords.
fn maintenance_uri(keyword_dsn: &str, dbname: &str) -> String {
    let kv: BTreeMap<&str, &str> = keyword_dsn
        .split_whitespace()
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let user = kv.get("user").copied().unwrap_or("postgres");
    let auth = match kv.get("password") {
        Some(password) => format!("{}:{}", userinfo(user), userinfo(password)),
        None => userinfo(user),
    };
    let host = kv.get("host").copied().unwrap_or("localhost");
    let port = kv.get("port").copied().unwrap_or("5432");
    format!("postgresql://{auth}@{host}:{port}/{dbname}?sslmode=disable")
}

/// Drop a tenant's catalog database and, since #1815, its role of the same
/// name. Two statements, not one batch: `DROP DATABASE` refuses to run inside
/// the implicit transaction a multi-statement batch is.
async fn drop_tenant_database(admin: &tokio_postgres::Client, name: &str) {
    for sql in [
        format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        format!("DROP ROLE IF EXISTS {name}"),
    ] {
        admin
            .batch_execute(&sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e:?}"));
    }
}

#[tokio::test]
async fn a_postgres_mode_tenant_attaches_its_lake_and_completes_a_run() {
    let Some(db) = common::fresh_db("provision_pg").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let admin_dsn = std::env::var("ER_TEST_PG_DSN").expect("fresh_db returned a database");
    let admin = pg::connect(&admin_dsn).await.unwrap();
    let tenant_db = tenant_database(ORG);
    assert_ne!(
        tenant_db,
        db.name(),
        "the tenant must not be the control plane"
    );
    drop_tenant_database(&admin, &tenant_db).await;
    drop_tenant_database(&admin, &tenant_database(OTHER)).await;
    drop_tenant_database(&admin, ESCAPE_DB).await;

    let root = std::env::temp_dir().join(format!("er_provision_pg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, TEST_YAML).unwrap();
    // The engine artifacts every provisioned tenant scores with. The TF file is
    // a COPY: `train` appends its snapshot to the file it is pointed at.
    let lexicon = root.join("lexicon.csv");
    std::fs::write(&lexicon, LEXICON).unwrap();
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
    let maint = maintenance_uri(&admin_dsn, db.name());
    let profile = Profile {
        mode: Mode::Postgres,
        root: root.clone(),
        config_template: template.clone(),
        account_config_template: None,
        maint_dsn: Some(maint),
        // A local data path, as #1722's recommended layout puts it on EFS.
        data_template: Some(format!("{}/lakes/{{org}}/", root.display())),
        env_extra: env_extra.as_object().unwrap().clone(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };

    // ---- phase 1: the plan names a catalog DuckLake can attach -------------
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Ok(Some(profile.clone())))
        .with_purge_grace_seconds(0));
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", &format!(r#"{{"name":"{ORG}"}}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = json_body(resp).await;
    assert_eq!(created["tenant"], tenant_db.as_str(), "{created}");
    let org = pg::get_org(&client, ORG).await.unwrap().unwrap();
    let stored = org.env["ER_LAKE_CATALOG"].as_str().unwrap().to_string();
    let data = org.env["ER_LAKE_DATA_PATH"].as_str().unwrap().to_string();
    // DuckLake chooses its Postgres catalog by the `postgres:` prefix; without
    // it the string is opened as a file path (#1796). The query rides along,
    // so the catalog connection has the maintenance DSN's TLS posture. The
    // login is the tenant's own role and the env holds NO password: an env is
    // credential-free (#1815, pg.rs `credential_key_shape`). Printed by length
    // only, never by value.
    assert!(
        stored.starts_with(&format!("postgres:postgresql://{tenant_db}@")),
        "the stored catalog names the tenant role and no password ({} chars)",
        stored.len()
    );
    assert!(
        stored.ends_with(&format!("/{tenant_db}?sslmode=disable")),
        "the catalog is the tenant's own database with the maintenance DSN's query ({} chars)",
        stored.len()
    );
    assert_eq!(data, root.join("lakes/pgmode/").to_string_lossy());

    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the lake phases (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    // ---- phase 2: the provision job builds the lake in the tenant database --
    let queued = pg::list_jobs(&client, &org.id)
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.kind == "provision")
        .expect("the provision job is queued");
    let mut harness =
        executor_harness::Harness::start_with_profile(&dsn, root.clone(), Ok(Some(profile))).await;
    let settled = harness
        .run_to_settlement(&client, &org.id, &queued.id)
        .await;
    assert_eq!(
        settled,
        "succeeded",
        "the provision job settled {settled:?}: {:?}",
        er_entities::task_instance::read::by_job(&client, &org.id, &queued.id)
            .await
            .unwrap()
            .iter()
            .map(|r| (r.task_id.clone(), r.state.clone(), r.error_detail.clone()))
            .collect::<Vec<_>>()
    );
    let org = pg::get_org(&client, ORG).await.unwrap().unwrap();
    assert_eq!(org.state, "active", "provisioning promotes the org");
    // What a lake is opened with: the stored catalog plus the tenant role's
    // password, merged in memory (#1815).
    let catalog = org.lake_env()["ER_LAKE_CATALOG"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(
        catalog, stored,
        "provisioning recorded the tenant role's password"
    );
    // The catalog lives in the tenant's own database, made by the maintenance
    // connection's CREATE DATABASE, unchanged by #1796.
    let tenant = pg::connect(&common::with_dbname(&admin_dsn, &tenant_db))
        .await
        .expect("the provision job created the tenant database");
    let metadata: i64 = tenant
        .query_one(
            "SELECT count(*) FROM information_schema.tables WHERE table_name LIKE 'ducklake_%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        metadata > 0,
        "DuckLake's metadata tables are in {tenant_db}"
    );
    {
        // Scoped: an open writer here would hold the catalog the next phase's
        // pods attach (see pg_run_all_pipeline.rs).
        let session = er_cli::open_lake(&catalog, &data).expect("the tenant's lake attaches");
        assert!(session.lake_table_exists("raw_records").unwrap());
        assert!(session.lake_table_exists("schema_migrations").unwrap());
    }

    // ---- phase 3: a run completes over it ----------------------------------
    let drop_root = root.join(ORG).join("drop");
    for source in ["crm", "billing", "webforms"] {
        std::fs::copy(
            repo_fixture(&format!("base_10/base/{source}.csv")),
            drop_root.join(format!("{source}.csv")),
        )
        .unwrap();
    }
    let resp = router
        .clone()
        .oneshot(op(
            "POST",
            &format!("/v1/orgs/{ORG}/datasets/default/jobs"),
            r#"{"kind":"run_all_full"}"#,
        ))
        .await
        .unwrap();
    assert!(resp.status().is_success(), "{}", resp.status());
    let run_id = json_body(resp).await["id"].as_str().unwrap().to_string();
    let settled = harness.run_to_settlement(&client, &org.id, &run_id).await;
    assert_eq!(
        settled,
        "succeeded",
        "the run settled {settled:?}: {:?}",
        er_entities::task_instance::read::by_job(&client, &org.id, &run_id)
            .await
            .unwrap()
            .iter()
            .filter(|r| r.live == Some(true))
            .map(|r| (r.task_id.clone(), r.state.clone(), r.error_detail.clone()))
            .collect::<Vec<_>>()
    );
    let pairs = {
        let session = er_cli::open_lake(&catalog, &data).expect("re-open the lake the pods wrote");
        er_entities::entity_membership::read::all_pairs_live(session.connection()).expect("pairs")
    };
    let mut by_entity: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for r in &pairs {
        by_entity
            .entry(&r.entity_id)
            .or_default()
            .insert(&r.record_key);
    }
    assert_eq!(
        by_entity.len(),
        10,
        "base_10 resolves to ten entities in the Postgres-catalog lake"
    );
    // The org's usage counts those records by opening every dataset's lake
    // from the org's dataset LIST, not one dataset at a time. A list loader
    // that did not carry the catalog-role password opened nothing and counted
    // 0 (#1815), which the founder's free-plan journey caught on kind.
    let resp = router
        .clone()
        .oneshot(op("GET", &format!("/v1/orgs/{ORG}/usage"), ""))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let usage = json_body(resp).await;
    assert!(
        usage["records"].as_i64().unwrap_or(0) > 0,
        "the org's usage counts the records its lake holds: {usage}"
    );

    // ---- phase 4: a second dataset, and its purge --------------------------
    //
    // A named dataset shares the tenant database, separated by its own DuckLake
    // METADATA_SCHEMA (`ds_<name>`). Its purge DROPs that schema through
    // tokio-postgres, which takes the plain DSN while the dataset env holds the
    // catalog in DuckLake's form, so this is the path that proves the prefix is
    // stripped before connecting (#1796).
    let key = created["admin_key"].as_str().unwrap().to_owned();
    let resp = router
        .clone()
        .oneshot(as_bearer(
            "POST",
            &format!("/v1/orgs/{ORG}/datasets"),
            &key,
            r#"{"name":"second","entity_type":"person"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let made = json_body(resp).await;
    let job = made["job_id"].as_str().unwrap().to_owned();
    let settled = harness.run_to_settlement(&client, &org.id, &job).await;
    assert_eq!(
        settled,
        "succeeded",
        "the second dataset's provision settled {settled:?}: {:?}",
        er_entities::task_instance::read::by_job(&client, &org.id, &job)
            .await
            .unwrap()
            .iter()
            .map(|r| (r.task_id.clone(), r.state.clone(), r.error_detail.clone()))
            .collect::<Vec<_>>()
    );
    let second = pg::get_dataset(&client, &org.id, "second")
        .await
        .unwrap()
        .expect("the second dataset exists");
    let second_catalog = second.lake_env()["ER_LAKE_CATALOG"]
        .as_str()
        .unwrap()
        .to_string();
    let second_data = second.env["ER_LAKE_DATA_PATH"]
        .as_str()
        .unwrap()
        .to_string();
    let schema = second.env["ER_LAKE_CATALOG_SCHEMA"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(second_catalog.starts_with("postgres:"), "{second_catalog}");
    assert_eq!(schema, "ds_second");
    {
        let session = er_cli::open_lake_with(&second_catalog, &second_data, Some(&schema))
            .expect("the second dataset's lake attaches");
        assert!(session.lake_table_exists("raw_records").unwrap());
    }
    assert!(tenant_schema_exists(&tenant, &schema).await);
    let resp = router
        .clone()
        .oneshot(as_bearer(
            "DELETE",
            &format!("/v1/orgs/{ORG}/datasets/second"),
            &key,
            "",
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let purge = json_body(resp).await["job_id"].as_str().unwrap().to_owned();
    let settled = harness.run_to_settlement(&client, &org.id, &purge).await;
    assert_eq!(
        settled,
        "succeeded",
        "the dataset purge settled {settled:?}: {:?}",
        er_entities::task_instance::read::by_job(&client, &org.id, &purge)
            .await
            .unwrap()
            .iter()
            .map(|r| (r.task_id.clone(), r.state.clone(), r.error_detail.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        !tenant_schema_exists(&tenant, &schema).await,
        "the purge dropped the dataset's catalog schema"
    );
    {
        // ...and only that schema: the default dataset's lake still attaches,
        // with the password read in phase 2. That second half is the guard
        // against rotation (#1815): `create_catalog` runs again for every
        // dataset an org adds, and once minted a fresh password each time,
        // which locked out every session still holding the old one.
        let session =
            er_cli::open_lake(&catalog, &data).expect("the default dataset's lake survives");
        assert!(session.lake_table_exists("raw_records").unwrap());
    }
    drop(tenant);

    // ---- phase 5: one tenant's catalog credential reaches only its own -----
    //
    // #1815. A tenant's catalog DSN is handed to its task pods, which run
    // tenant SQL, so it must be the tenant's OWN role: one that can open its
    // own catalog database, cannot connect to another tenant's, and cannot
    // create a database. The credential checked is exactly the one a pod gets,
    // `lake_env_for_job`, which the work-order resolver builds its lake env
    // from.
    let other_db = tenant_database(OTHER);
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", &format!(r#"{{"name":"{OTHER}"}}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let other = pg::get_org(&client, OTHER).await.unwrap().unwrap();
    let other_provision = pg::list_jobs(&client, &other.id)
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.kind == "provision")
        .expect("the second tenant's provision job is queued");
    let settled = harness
        .run_to_settlement(&client, &other.id, &other_provision.id)
        .await;
    assert_eq!(settled, "succeeded", "the second tenant's provision");

    let org = pg::get_org(&client, ORG).await.unwrap().unwrap();
    let (pod_env, _) = pg::lake_env_for_job(&client, &org, None)
        .await
        .unwrap()
        .expect("the tenant's lake env");
    let pod_catalog = pod_env["ER_LAKE_CATALOG"].as_str().unwrap().to_string();
    let own_dsn = er_server::provision::catalog_connection_dsn(&pod_catalog).to_string();
    let own = pg::connect(&own_dsn)
        .await
        .expect("a tenant's catalog credential opens its own catalog database");
    let crossed = own_dsn.replace(&format!("/{tenant_db}?"), &format!("/{other_db}?"));
    assert_ne!(
        crossed, own_dsn,
        "the DSN was re-pointed at the other tenant"
    );
    assert!(
        pg::connect(&crossed).await.is_err(),
        "tenant {ORG}'s catalog credential reached tenant {OTHER}'s database"
    );
    let escaped = own
        .batch_execute(&format!("CREATE DATABASE {ESCAPE_DB}"))
        .await;
    drop_tenant_database(&admin, ESCAPE_DB).await;
    assert!(
        escaped.is_err(),
        "tenant {ORG}'s catalog credential could create a database"
    );
    drop(own);
    // ...and the role is the tenant's own, while the env the rows hold names it
    // with no password: an env is credential-free (pg.rs `credential_key_shape`).
    assert!(
        own_dsn.starts_with(&format!("postgresql://{tenant_db}:")),
        "the catalog role is the tenant's own"
    );
    let stored = org.env["ER_LAKE_CATALOG"].as_str().unwrap();
    assert!(
        stored.starts_with(&format!("postgres:postgresql://{tenant_db}@")),
        "the stored catalog names the tenant role and no password, got a DSN of {} chars",
        stored.len()
    );

    // The org purge drops the tenant's role with its database.
    let resp = router
        .clone()
        .oneshot(op("DELETE", &format!("/v1/orgs/{OTHER}"), ""))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    let purge = json_body(resp).await["job_id"].as_str().unwrap().to_owned();
    let settled = harness.run_to_settlement(&client, &other.id, &purge).await;
    assert_eq!(settled, "succeeded", "the second tenant's org purge");
    let left: i64 = admin
        .query_one(
            "SELECT (SELECT count(*) FROM pg_roles WHERE rolname = $1) \
                  + (SELECT count(*) FROM pg_database WHERE datname = $1)",
            &[&other_db],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(left, 0, "the purge dropped {other_db}'s role and database");

    drop_tenant_database(&admin, &tenant_db).await;
    let _ = std::fs::remove_dir_all(Path::new(&root));
}
