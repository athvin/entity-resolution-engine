//! Tenant auto-provisioning (D8) over a real Postgres (behind `ER_TEST_PG_DSN`):
//! the `POST /v1/orgs` auto branch, the `provision` job that finishes the work,
//! the unconfigured 503 that was the only behaviour before this, the
//! founder's choice of people or accounts reaching the default dataset
//! (#1721), what a replay does to an active, a failed and a suspended org
//! (#1732), and the org's own copy of the engine files (#1827). Run with:
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!     cargo test -p er-server --test pg_provision
//!
//! ONE `#[tokio::test]` with sequential phases, like every other `pg_*` file:
//! the Postgres tier shares one control-plane schema, so two tests that each
//! drop it deadlock against each other through the `orgs_history` trigger
//! (`pg_serial.rs` enforces this).
//!
//! `local` mode only. The `postgres` mode's extra step is `CREATE DATABASE`,
//! which needs a maintenance connection with createdb rights and leaves a
//! database behind on the test server; its path derivation is covered by unit
//! tests in `provision.rs`, and the job arm it shares with local mode is
//! exercised here.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile, ProfileError};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;
use crate::executor_harness;

const TEST_YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");
/// The account starter: the account fixture coherent with the account model,
/// the same file the dev stack provisions accounts from.
const ACCOUNT_YAML: &str = include_str!("../../../../fixtures/static/acct_10/config.yaml");

fn op(method: &str, uri: &str, body: Body) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, "Bearer op-secret")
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

#[tokio::test]
async fn provisioning_a_tenant_end_to_end() {
    let Some(db) = common::fresh_db("provision").await else {
        return;
    };
    let dsn = db.dsn().to_string();

    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_provision_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, TEST_YAML).unwrap();

    // ---- phase 1: unconfigured is still the 503 -------------------------
    //
    // The behaviour before D8, and the reason the existing `pg_orgs`
    // assertion stays meaningful: it now tests the UNCONFIGURED path rather
    // than an unimplemented one. An operator who has not opted in sees no
    // change at all.
    //
    // Profiles are constructed directly rather than through the environment:
    // `std::env::set_var` is `unsafe` in edition 2024 and this workspace denies
    // `unsafe_code`, which is why `AppState` carries the profile at all. The env
    // PARSING is covered by `provision.rs`'s own unit tests.
    let unconfigured = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    let resp = unconfigured
        .oneshot(op("POST", "/v1/orgs", Body::from(r#"{"name":"nope"}"#)))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "with no ER_PROVISION_MODE the auto branch must still refuse"
    );

    // ---- phase 2: switched on but misconfigured names the variable ------
    //
    // Worth its own phase because the alternative — treating a broken profile
    // as "provisioning is off" — would have an operator who configured it
    // staring at a 503 with nothing to fix.
    let broken = app(AppState::with_pg("op-secret".to_string(), dsn.clone())
        .with_provision(Err(ProfileError::Missing("ER_PROVISION_ROOT"))));
    let resp = broken
        .oneshot(op("POST", "/v1/orgs", Body::from(r#"{"name":"nope2"}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let detail = json_body(resp).await["detail"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        detail.contains("ER_PROVISION_ROOT"),
        "the refusal should name the missing variable, got {detail:?}"
    );

    // ---- phase 3: the real thing ----------------------------------------
    //
    // With the org's own engine files (#1827): the TF path names `{org}`, and
    // the seed directory is copied into the org's `_engine/`.
    let seed = root.join("engine-seed");
    std::fs::create_dir_all(&seed).unwrap();
    std::fs::write(seed.join("model.tf.csv"), "model_version,tf_snapshot_id\n").unwrap();
    let org_tf = root.join("acme/_engine/model.tf.csv");
    let env_extra = serde_json::json!({
        "ER_DUCKDB_THREADS": "2",
        "ER_TF_PATH": root.join("{org}/_engine/model.tf.csv"),
    });
    let router = app(
        AppState::with_pg("op-secret".to_string(), dsn.clone()).with_provision(Ok(Some(Profile {
            mode: Mode::Local,
            root: root.clone(),
            config_template: template.clone(),
            account_config_template: None,
            maint_dsn: None,
            data_template: None,
            env_extra: env_extra.as_object().unwrap().clone(),
            account_env_extra: serde_json::Map::new(),
            engine_seed_dir: Some(seed.clone()),
        }))),
    );
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(r#"{"name":"acme"}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let created = json_body(resp).await;

    // The response shape the BFF and the Playwright mock already agree on.
    assert_eq!(created["name"], "acme");
    assert_eq!(created["state"], "provisioning");
    assert_eq!(created["config_version"], 1);
    assert!(created["job_id"].as_str().is_some(), "{created}");
    assert!(created["admin_key_id"].as_str().is_some(), "{created}");
    // The one-time admin key: a real key, returned once. The UI asserts the
    // `erk_` prefix, which is how a customer knows what they were handed.
    let admin_key = created["admin_key"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        admin_key.starts_with("erk_"),
        "the one-time admin key must be a real key, got {admin_key:?}"
    );
    // Local mode has no catalog database, so no `tenant`.
    assert!(created["tenant"].is_null(), "{created}");

    // ...and that key WORKS, which is the half a shape assertion would miss: a
    // customer handed a key that cannot authenticate has been handed nothing.
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v1/orgs/acme")
                .header(header::AUTHORIZATION, format!("Bearer {admin_key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "the returned admin key must authenticate against its own org"
    );

    // The org is NOT usable yet: provisioning, with its lake still to build.
    let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
    assert_eq!(org.state, "provisioning");
    // Derived paths, with the operator's extra env kept alongside.
    let env = &org.env;
    assert_eq!(
        env.get("ER_LAKE_CATALOG").and_then(|v| v.as_str()),
        Some(
            root.join("acme/lake/catalog.ducklake")
                .to_string_lossy()
                .as_ref()
        )
    );
    assert_eq!(
        env.get("ER_DUCKDB_THREADS").and_then(|v| v.as_str()),
        Some("2"),
        "ER_PROVISION_ENV_JSON should be merged in"
    );
    // config_path and env.ER_CONFIG_PATH agree — the D5 invariant, which
    // provisioning has to satisfy like any other caller.
    assert_eq!(
        env.get("ER_CONFIG_PATH").and_then(|v| v.as_str()),
        Some(root.join("acme/config.yaml").to_string_lossy().as_ref())
    );

    // The starter config is on disk and published as version 1, so the upload
    // path and the config studio have an active config from the start.
    assert!(root.join("acme/config.yaml").exists());
    assert!(root.join("acme/drop").is_dir());
    assert_eq!(org.active_config_version, Some(1));
    // The org's env names its own TF copy, and the copy is there before its
    // first run (#1827).
    assert_eq!(
        env.get("ER_TF_PATH").and_then(|v| v.as_str()),
        Some(org_tf.to_string_lossy().as_ref())
    );
    assert_eq!(
        std::fs::read_to_string(&org_tf).unwrap(),
        "model_version,tf_snapshot_id\n"
    );

    // A suspended-or-provisioning org refuses work (D6), which is what keeps a
    // half-built tenant from being handed jobs.
    let resp = router
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/acme/datasets/default/jobs",
            Body::from(r#"{"kind":"run_all_full"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::CONFLICT,
        "a provisioning tenant must not accept jobs yet"
    );

    // ---- phase 4: a replay is idempotent --------------------------------
    //
    // `POST /v1/orgs` is an upsert and the provision job carries
    // `provision:<org>` as its idempotency key, so a retried request must not
    // produce a second tenant or a second job.
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(r#"{"name":"acme"}"#)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let jobs = pg::list_jobs(&client, &org.id).await.unwrap();
    let provisions = jobs.iter().filter(|j| j.kind == "provision").count();
    assert_eq!(
        provisions, 1,
        "the idempotency key should collapse a replayed provision, got {provisions}"
    );

    // ---- phase 5: the provision job builds the lake at the catalog version --
    //
    // Needs the ducklake extension (the lake is opened to create its tables),
    // which is why this phase is gated like the lake tiers are.
    //
    // The profile goes to the EXECUTOR rather than into a dispatcher call:
    // `create_catalog` reads it from `ExecutorConfig`, which is the seam that
    // makes this testable on the task path at all. A test here cannot set an
    // environment variable — `std::env::set_var` is `unsafe` in edition 2024
    // and the workspace denies `unsafe_code` — so before that seam existed,
    // nothing under `tests/` so much as mentioned `create_catalog` or
    // `lake_init`, and provisioning had no coverage on the only path that
    // runs it.
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() == Ok("1") {
        let profile = Ok(Some(Profile {
            mode: Mode::Local,
            root: root.clone(),
            config_template: template.clone(),
            account_config_template: None,
            maint_dsn: None,
            data_template: None,
            env_extra: env_extra.as_object().unwrap().clone(),
            account_env_extra: serde_json::Map::new(),
            engine_seed_dir: Some(seed.clone()),
        }));
        // The dispatcher's `create_catalog` seeds too, and never over a file
        // the org already has (#1827): a file the seed gained since phase 3
        // is filled in, and the TF the org has trained into is kept.
        let trained = "model_version,tf_snapshot_id\ntrained-r1,tf-r1\n";
        std::fs::write(seed.join("lexicon.csv"), "name,variant\n").unwrap();
        std::fs::write(&org_tf, trained).unwrap();
        let queued = pg::list_jobs(&client, &org.id)
            .await
            .unwrap()
            .into_iter()
            .find(|j| j.kind == "provision")
            .expect("the provision job is queued");
        let mut harness =
            executor_harness::Harness::start_with_profile(&dsn, root.clone(), profile).await;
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
        assert!(root.join("acme/_engine/lexicon.csv").is_file());
        assert_eq!(std::fs::read_to_string(&org_tf).unwrap(), trained);
        let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
        assert_eq!(org.state, "active", "provisioning promotes the org");
        // The default dataset was converged while the org was still
        // provisioning; the activate step must take it along, or the dataset
        // guard renders every fresh tenant as perpetually setting up.
        let ds = pg::get_dataset(&client, &org.id, "default")
            .await
            .unwrap()
            .expect("the default dataset exists from the org's first moment");
        assert_eq!(ds.state, "active", "activation promotes the dataset too");
        // The lake exists with every DDL-owned relation and a ledger that says
        // which catalog version created them.
        let catalog = org.env["ER_LAKE_CATALOG"].as_str().unwrap();
        let data = org.env["ER_LAKE_DATA_PATH"].as_str().unwrap();
        let session = er_cli::open_lake(catalog, data).unwrap();
        assert!(session.lake_table_exists("raw_records").unwrap());
        assert!(session.lake_table_exists("schema_migrations").unwrap());
        let ledger =
            er_entities::lake_schema_migration::read::latest(session.connection()).unwrap();
        assert_eq!(
            ledger.first().map(|r| r.catalog_hash.as_str()),
            Some(er_server::schema::lake_catalog_hash().as_str())
        );
        // ...and the control plane cached the position.
        let states = er_entities::tenant_schema_state::read::list(&client)
            .await
            .unwrap();
        let state = states.iter().find(|s| s.org_id == org.id).unwrap();
        assert_eq!(state.status, "migrated");
        assert_eq!(state.catalog_hash, er_server::schema::lake_catalog_hash());
    } else {
        eprintln!("skipping the provision-job phase (set DEDUPE_E2E_DUCKLAKE=1 to run)");
    }

    replays(&client, &router, &root).await;
    entity_types(&client, &dsn, &router, &root, &template).await;

    let _ = std::fs::remove_dir_all(&root);
}

/// POST a body to `/v1/orgs` as the operator; the status and the `detail`.
async fn post_org(router: &axum::Router, body: &str) -> (StatusCode, String) {
    let resp = router
        .clone()
        .oneshot(op("POST", "/v1/orgs", Body::from(body.to_string())))
        .await
        .unwrap();
    let status = resp.status();
    let detail = json_body(resp).await["detail"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    (status, detail)
}

/// Rows of `table` belonging to `org_id`. The table name is a literal at
/// every call site.
async fn count_for(client: &tokio_postgres::Client, table: &str, org_id: &str) -> i64 {
    client
        .query_one(
            &format!("SELECT count(*) FROM public.{table} WHERE org_id = $1"),
            &[&org_id],
        )
        .await
        .unwrap()
        .get(0)
}

/// POST `{"name": org}` as the operator; the status and the body.
async fn replay(router: &axum::Router, org: &str) -> (StatusCode, serde_json::Value) {
    let resp = router
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs",
            Body::from(serde_json::json!({ "name": org }).to_string()),
        ))
        .await
        .unwrap();
    (resp.status(), json_body(resp).await)
}

/// #1732: what a replay of `POST /v1/orgs` does at each point of an org's
/// provisioning.
async fn replays(client: &tokio_postgres::Client, router: &axum::Router, root: &std::path::Path) {
    // ---- an ACTIVE org is answered as it is, and nothing is written ------
    // Phase 5 activated acme when the lake tier ran; otherwise do what its
    // `activate` step does, so this phase runs on every Postgres tier.
    let org = pg::get_org(client, "acme").await.unwrap().unwrap();
    if org.state != "active" {
        client
            .execute(
                "UPDATE public.jobs SET state = 'succeeded' WHERE org_id = $1 AND kind = 'provision'",
                &[&org.id],
            )
            .await
            .unwrap();
        assert!(
            pg::set_org_state(client, "acme", "active", "provisioning")
                .await
                .unwrap()
        );
        client
            .execute(
                "UPDATE public.datasets SET state = 'active' WHERE org_id = $1",
                &[&org.id],
            )
            .await
            .unwrap();
    }
    let provision_job = pg::list_jobs(client, &org.id)
        .await
        .unwrap()
        .into_iter()
        .find(|j| j.kind == "provision")
        .unwrap()
        .id;
    // The tenant has made the workspace its own since.
    let config_path = root.join("acme/config.yaml");
    let customised = format!(
        "{}\n# the tenant's own edit\n",
        std::fs::read_to_string(&config_path).unwrap()
    );
    std::fs::write(&config_path, &customised).unwrap();
    let keys = count_for(client, "api_keys", &org.id).await;
    let versions = count_for(client, "config_versions", &org.id).await;

    let (status, body) = replay(router, "acme").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "a replay of a provisioned org answers it as it is, not as a new provisioning: {body}"
    );
    assert_eq!(body["state"], "active", "{body}");
    assert_eq!(body["job_id"], provision_job.as_str(), "{body}");
    assert_eq!(body["config_version"], 1, "{body}");
    assert!(
        body.get("admin_key").is_none(),
        "no second one-time key: {body}"
    );
    let after = pg::get_org(client, "acme").await.unwrap().unwrap();
    assert_eq!(
        after.state, "active",
        "the replay used to step the org back to provisioning, where nothing promotes it again"
    );
    assert_eq!(
        pg::get_dataset(client, &org.id, "default")
            .await
            .unwrap()
            .unwrap()
            .state,
        "active"
    );
    assert_eq!(
        count_for(client, "api_keys", &org.id).await,
        keys,
        "no key minted"
    );
    assert_eq!(
        count_for(client, "config_versions", &org.id).await,
        versions,
        "the starter is not published again over the tenant's config"
    );
    assert_eq!(
        std::fs::read_to_string(&config_path).unwrap(),
        customised,
        "the workspace is not rewritten from the template"
    );

    // ---- a PROVISIONING org whose provision job failed is retried --------
    let (status, first) = replay(router, "replayco").await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let replayco = pg::get_org(client, "replayco").await.unwrap().unwrap();
    let failed = first["job_id"].as_str().unwrap().to_string();
    client
        .execute(
            "UPDATE public.jobs SET state = 'failed' WHERE id = $1",
            &[&failed],
        )
        .await
        .unwrap();
    let versions = count_for(client, "config_versions", &replayco.id).await;
    let (status, retried) = replay(router, "replayco").await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "a resumed provisioning: {retried}"
    );
    assert_eq!(retried["state"], "provisioning", "{retried}");
    let retry = retried["job_id"].as_str().unwrap().to_string();
    assert_ne!(
        retry, failed,
        "handing back the failed job would leave the org provisioning for good"
    );
    assert_eq!(
        count_for(client, "config_versions", &replayco.id).await,
        versions,
        "the starter the first attempt published is kept, not stacked"
    );
    // ...and a replay of THAT finds the retry rather than queueing a third.
    let (status, again) = replay(router, "replayco").await;
    assert_eq!(status, StatusCode::CREATED, "{again}");
    assert_eq!(again["job_id"], retry.as_str(), "{again}");

    // ---- a SUSPENDED org is refused, and nothing is written --------------
    assert!(
        pg::set_org_state(client, "replayco", "suspended", "provisioning")
            .await
            .unwrap()
    );
    let keys = count_for(client, "api_keys", &replayco.id).await;
    let (status, refused) = replay(router, "replayco").await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(
        pg::get_org(client, "replayco")
            .await
            .unwrap()
            .unwrap()
            .state,
        "suspended"
    );
    assert_eq!(
        count_for(client, "api_keys", &replayco.id).await,
        keys,
        "no key for an org an operator stopped"
    );
}

/// The type `org`'s default dataset was born as.
async fn default_type(client: &tokio_postgres::Client, org: &str) -> String {
    let row = pg::get_org(client, org).await.unwrap().unwrap();
    pg::get_dataset(client, &row.id, "default")
        .await
        .unwrap()
        .expect("the default dataset exists from the org's first moment")
        .entity_type
}

/// #1721: the founder's choice of people or accounts reaches the default
/// dataset. Each case gets its own org name, so none inherits another's state.
///
/// `person_only` is phase 3's router, whose profile names a person starter
/// only — every profile configured before the split looks like that.
async fn entity_types(
    client: &tokio_postgres::Client,
    dsn: &str,
    person_only: &axum::Router,
    root: &std::path::Path,
    person_template: &std::path::Path,
) {
    let account_template = root.join("starter-account.yaml");
    std::fs::write(&account_template, ACCOUNT_YAML).unwrap();
    let profile = |account: Option<std::path::PathBuf>| {
        app(
            AppState::with_pg("op-secret".to_string(), dsn.to_string()).with_provision(Ok(Some(
                Profile {
                    mode: Mode::Local,
                    root: root.to_path_buf(),
                    config_template: person_template.to_path_buf(),
                    account_config_template: account,
                    maint_dsn: None,
                    data_template: None,
                    env_extra: serde_json::Map::new(),
                    account_env_extra: serde_json::Map::new(),
                    engine_seed_dir: None,
                },
            ))),
        )
    };
    let both = profile(Some(account_template.clone()));

    // No entity_type is today's behaviour: phase 3's org is a person org.
    assert_eq!(default_type(client, "acme").await, "person");

    // ---- accounts asked for: an account dataset, from the account starter --
    let (status, detail) = post_org(&both, r#"{"name":"globex","entity_type":"account"}"#).await;
    assert_eq!(status, StatusCode::CREATED, "{detail}");
    assert_eq!(
        default_type(client, "globex").await,
        "account",
        "a founder who chose accounts gets an account workspace"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("globex/config.yaml")).unwrap(),
        ACCOUNT_YAML,
        "the account starter is what lands on disk"
    );
    let globex = pg::get_org(client, "globex").await.unwrap().unwrap();
    let ds = pg::get_dataset(client, &globex.id, "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ds.active_config_version,
        Some(1),
        "the account starter is published as the account dataset's v1"
    );

    // ...and the provision JOB finishes it with the same starter. Its
    // `create_catalog` writes the workspace config when the request side did
    // not, and must pick the starter by the default dataset's type rather than
    // the person one. The file is removed first so the job has to write it.
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() == Ok("1") {
        std::fs::remove_file(root.join("globex/config.yaml")).unwrap();
        let queued = pg::list_jobs(client, &globex.id)
            .await
            .unwrap()
            .into_iter()
            .find(|j| j.kind == "provision")
            .expect("the provision job is queued");
        let profile = Ok(Some(Profile {
            mode: Mode::Local,
            root: root.to_path_buf(),
            config_template: person_template.to_path_buf(),
            account_config_template: Some(account_template.clone()),
            maint_dsn: None,
            data_template: None,
            env_extra: serde_json::Map::new(),
            account_env_extra: serde_json::Map::new(),
            engine_seed_dir: None,
        }));
        let mut harness =
            executor_harness::Harness::start_with_profile(dsn, root.to_path_buf(), profile).await;
        let settled = harness
            .run_to_settlement(client, &globex.id, &queued.id)
            .await;
        assert_eq!(settled, "succeeded", "the account provision job");
        assert_eq!(
            std::fs::read_to_string(root.join("globex/config.yaml")).unwrap(),
            ACCOUNT_YAML,
            "the job wrote the account starter, not the person one"
        );
        assert_eq!(default_type(client, "globex").await, "account");
    }

    // ---- people asked for, explicitly: as if nothing were asked ------------
    let (status, detail) = post_org(&both, r#"{"name":"hooli","entity_type":"person"}"#).await;
    assert_eq!(status, StatusCode::CREATED, "{detail}");
    assert_eq!(default_type(client, "hooli").await, "person");
    assert_eq!(
        std::fs::read_to_string(root.join("hooli/config.yaml")).unwrap(),
        TEST_YAML
    );

    // ---- an unknown type is a 422, and creates nothing ---------------------
    let (status, detail) =
        post_org(&both, r#"{"name":"initech","entity_type":"organisation"}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{detail}");
    assert!(detail.contains("organisation"), "{detail}");
    assert!(pg::get_org(client, "initech").await.unwrap().is_none());

    // ---- a replay asking for the other type is refused, and changes nothing
    let (status, detail) = post_org(&both, r#"{"name":"globex","entity_type":"person"}"#).await;
    assert_eq!(status, StatusCode::CONFLICT, "{detail}");
    assert_eq!(default_type(client, "globex").await, "account");
    // ...while a replay asking for the same type is idempotent (#1732): an org
    // the gated phase above activated is answered as it is (200), and one
    // still provisioning resumes (201).
    let expected = if pg::get_org(client, "globex").await.unwrap().unwrap().state == "active" {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let (status, detail) = post_org(&both, r#"{"name":"globex","entity_type":"account"}"#).await;
    assert_eq!(status, expected, "{detail}");
    assert_eq!(default_type(client, "globex").await, "account");

    // ---- entity_type is auto-provisioning's; bring-your-own refuses it -----
    let (status, detail) = post_org(
        &both,
        r#"{"name":"byo","entity_type":"account","config_path":"/configs/byo.yaml"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{detail}");
    assert!(pg::get_org(client, "byo").await.unwrap().is_none());

    // ---- no account starter configured: refused, never the person one -----
    let (status, detail) = post_org(
        person_only,
        r#"{"name":"umbrella","entity_type":"account"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{detail}");
    assert!(
        detail.contains("ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT"),
        "the refusal names the variable to set, got {detail:?}"
    );
    assert!(pg::get_org(client, "umbrella").await.unwrap().is_none());

    // ---- a starter in the wrong slot is the operator's error, said so ------
    let misfiled = profile(Some(person_template.to_path_buf()));
    let (status, detail) =
        post_org(&misfiled, r#"{"name":"vandelay","entity_type":"account"}"#).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{detail}");
    assert!(
        detail.contains("declares entity_type `person`")
            && detail.contains("ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT"),
        "{detail}"
    );
    assert!(pg::get_org(client, "vandelay").await.unwrap().is_none());

    // ---- a tenant admin's account dataset gets the account starter too -----
    //
    // The dataset auto path read the one template whatever the type, so an
    // account dataset's v1 was the person starter. `hooli` is a person org;
    // its account dataset must still start from accounts.
    assert!(
        pg::set_org_state(client, "hooli", "active", "provisioning")
            .await
            .unwrap()
    );
    let resp = both
        .clone()
        .oneshot(op(
            "POST",
            "/v1/orgs/hooli/datasets",
            Body::from(r#"{"name":"crm","entity_type":"account"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);
    assert_eq!(
        std::fs::read_to_string(root.join("hooli/crm/config.yaml")).unwrap(),
        ACCOUNT_YAML
    );
}
