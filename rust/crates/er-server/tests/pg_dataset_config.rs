//! #1010: a tenant admin configures a dataset of its own through the public
//! contract — create, validate a draft, publish — and the publish lands on
//! THAT dataset, not the org's default one.
//!
//! Before #1010 the publish handler read its context off the org row, so a
//! publish to any second dataset overwrote the default dataset's config file,
//! classified its tier against the default's document and repointed the org;
//! `GET …/config` read the same org pointer, so every dataset was served the
//! default's config. Phase 3 pins both. Phase 1 and phase 4 pin #1671: an
//! auto-provisioned dataset's starter is published on that dataset, and a
//! store the bug already wrote heals at boot.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_dataset_config

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::provision::{Mode, Profile};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const YAML: &str = include_str!("../../er-cli/tests/fixtures/test.yaml");

async fn call(
    router: &axum::Router,
    method: &str,
    uri: &str,
    key: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn draft_and_publish(
    router: &axum::Router,
    key: &str,
    base: &str,
    yaml: &str,
) -> (i64, Value) {
    let (status, created) = call(
        router,
        "POST",
        &format!("{base}/config/versions"),
        key,
        Some(json!({ "yaml": yaml })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let version = created["version"].as_i64().unwrap();
    let (status, published) = call(
        router,
        "POST",
        &format!("{base}/config/versions/{version}/publish"),
        key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{published}");
    (version, published)
}

/// The auto-provisioned `web` dataset's starter, version 1.
async fn web_starter(router: &axum::Router, key: &str) -> Value {
    let (status, versions) = call(
        router,
        "GET",
        "/v1/orgs/acme/datasets/web/config/versions",
        key,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{versions}");
    versions
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == 1)
        .cloned()
        .unwrap_or_else(|| panic!("web has a starter v1: {versions}"))
}

#[tokio::test]
async fn a_tenant_admin_configures_its_own_dataset() {
    let Some(db) = common::fresh_db("dataset_config").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let root = std::env::temp_dir().join(format!("er_dataset_config_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let template = root.join("starter.yaml");
    std::fs::write(&template, YAML).unwrap();
    let profile = Profile {
        mode: Mode::Local,
        root: root.clone(),
        config_template: template,
        account_config_template: None,
        maint_dsn: None,
        data_template: None,
        env_extra: serde_json::Map::new(),
        account_env_extra: serde_json::Map::new(),
        engine_seed_dir: None,
    };
    let state =
        AppState::with_pg("op-secret".to_string(), dsn.clone()).with_provision(Ok(Some(profile)));
    let customer = er_server::customer_api::app(state.clone());
    let router = app(state);

    // --- Setup: a BYO org (active at once) and its keys ---------------------
    let default_path = root.join("default.yaml");
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({ "name": "acme", "config_path": default_path.to_string_lossy(), "drop_root": root.join("drop") })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let mut keys = std::collections::BTreeMap::new();
    for role in ["admin", "viewer"] {
        let (status, issued) = call(
            &router,
            "POST",
            "/v1/orgs/acme/api-keys",
            "op-secret",
            Some(json!({ "role": role })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{issued}");
        keys.insert(role, issued["key"].as_str().unwrap().to_owned());
    }
    let admin = keys["admin"].clone();
    let viewer = keys["viewer"].clone();
    let (default_v, _) =
        draft_and_publish(&router, &admin, "/v1/orgs/acme/datasets/default", YAML).await;

    // --- 1. Dataset lifecycle through the tenant's own admin key ------------
    // Auto-provisioned: the server derives the lake and seeds the starter.
    let (status, provisioning) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        &admin,
        Some(json!({ "name": "web", "display_name": "Web leads", "entity_type": "person" })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{provisioning}");
    assert_eq!(provisioning["state"], "provisioning", "{provisioning}");
    assert!(provisioning["job_id"].as_str().is_some(), "{provisioning}");
    let (status, web) = call(&router, "GET", "/v1/orgs/acme/datasets/web", &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{web}");
    assert_eq!(web["display_name"], "Web leads");
    // #1671: the starter is published on THIS dataset. Creation passed the
    // org id where the dataset id belonged, so the publish matched no row and
    // the dataset's active config stayed a draft with no `published_at`.
    let starter = web_starter(&router, &admin).await;
    assert_eq!(starter["state"], "published", "{starter}");
    assert_eq!(starter["tier"], "C", "{starter}");
    assert!(starter["published_at"].is_string(), "{starter}");
    // Operator-managed paths stay operator power.
    let (status, refused) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        &admin,
        Some(json!({ "name": "byo", "config_path": "/etc/passwd" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    // A viewer may not create; another org's admin cannot see this one.
    let (status, _) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        &viewer,
        Some(json!({ "name": "nope" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // A dataset still provisioning refuses a publish rather than racing it.
    let (status, draft) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/web/config/versions",
        &admin,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    let (status, refused) = call(
        &router,
        "POST",
        &format!(
            "/v1/orgs/acme/datasets/web/config/versions/{}/publish",
            draft["version"]
        ),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");

    // A second, active dataset with its own file (BYO, so it is active now).
    let second_path = root.join("crm2.yaml");
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({ "name": "crm2", "config_path": second_path.to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let base = "/v1/orgs/acme/datasets/crm2";

    // --- 2. Validate a draft before anything is stored ----------------------
    let versions_before = call(
        &router,
        "GET",
        &format!("{base}/config/versions"),
        &admin,
        None,
    )
    .await
    .1;
    let validate = |yaml: String| {
        let router = router.clone();
        let admin = admin.clone();
        async move {
            let (status, v) = call(
                &router,
                "POST",
                "/v1/orgs/acme/datasets/crm2/config/validate",
                &admin,
                Some(json!({ "yaml": yaml })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{v}");
            v
        }
    };
    let ok = validate(YAML.to_owned()).await;
    assert_eq!(ok["valid"], true, "{ok}");
    assert_eq!(ok["tier"], "C", "a first publish rebuilds everything: {ok}");
    assert!(ok["config_hash"].as_str().is_some(), "{ok}");

    // Every mistake at once, each with what to change.
    let broken = YAML
        .replace("email:        email_address", "emial:        email_address")
        .replace("priority_rank: 2", "priority_rank: 1")
        .replace("expr: \"phone_e164\"", "expr: \"phone_number\"");
    let bad = validate(broken).await;
    assert_eq!(bad["valid"], false, "{bad}");
    let problems: Vec<&str> = bad["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    for needle in [
        "maps `emial`, which is not a canonical person attribute",
        "share priority_rank 1",
        "unknown standardized column `phone_number`",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(needle)),
            "{needle}: {problems:?}"
        );
    }
    // #1612: every answer carries the per-source grain findings, and a valid
    // document has none that block.
    assert!(
        ok["findings"]
            .as_array()
            .is_some_and(|f| f.iter().all(|f| f["blocking"] == false)),
        "{ok}"
    );
    // A mapping that names an attribute twice still parses — the map keeps
    // the last column — so it is refused from the document text, coded and
    // counted as a blocking finding, and listed among the problems too.
    let doubled = YAML.replacen(
        "      email:        email_address\n",
        "      email:        email_address\n      email:        work_email\n",
        1,
    );
    let twice = validate(doubled.clone()).await;
    assert_eq!(twice["valid"], false, "{twice}");
    let p016: Vec<&Value> = twice["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == "P016")
        .collect();
    assert_eq!(p016.len(), 1, "{twice}");
    assert_eq!(p016[0]["blocking"], true, "{twice}");
    assert_eq!(p016[0]["source"], "crm", "{twice}");
    assert_eq!(p016[0]["column_name"], "email", "{twice}");
    assert!(
        p016[0]["message"]
            .as_str()
            .unwrap()
            .contains("so `email_address` is silently ignored"),
        "{twice}"
    );
    assert!(
        twice["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p.as_str().unwrap().contains("(P016)")),
        "{twice}"
    );
    let unparsable = validate("sources: [".to_owned()).await;
    assert_eq!(unparsable["valid"], false, "{unparsable}");
    assert!(unparsable["config_hash"].is_null(), "{unparsable}");
    let wrong_type = validate(format!("entity_type: account\n{YAML}")).await;
    assert!(
        wrong_type
            .to_string()
            .contains("dataset's entity type is fixed"),
        "{wrong_type}"
    );
    // Validation stored nothing.
    let versions_after = call(
        &router,
        "GET",
        &format!("{base}/config/versions"),
        &admin,
        None,
    )
    .await
    .1;
    assert_eq!(versions_before, versions_after);
    // Admin+ only, and scoped like every dataset route.
    let (status, _) = call(
        &router,
        "POST",
        &format!("{base}/config/validate"),
        &viewer,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/missing/config/validate",
        &admin,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Publish refuses what validate reported, before any job is queued.
    let (status, created) = call(
        &router,
        "POST",
        &format!("{base}/config/versions"),
        &admin,
        Some(
            json!({ "yaml": YAML.replace("given_name:   first_name", "givn_name:   first_name") }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, refused) = call(
        &router,
        "POST",
        &format!("{base}/config/versions/{}/publish", created["version"]),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"].as_str().unwrap().contains("givn_name"),
        "{refused}"
    );
    // And the coded grain refusal, the same way (#1612).
    let (status, created) = call(
        &router,
        "POST",
        &format!("{base}/config/versions"),
        &admin,
        Some(json!({ "yaml": doubled })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, refused) = call(
        &router,
        "POST",
        &format!("{base}/config/versions/{}/publish", created["version"]),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"].as_str().unwrap().contains("(P016)"),
        "{refused}"
    );

    // #1616: the survivorship preview is steward+, refuses a chain the golden
    // stage would refuse before it opens the lake, and stores nothing.
    let preview = format!("{base}/survivorship/preview");
    let (status, _) = call(
        &router,
        "POST",
        &preview,
        &viewer,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a viewer cannot enumerate golden values"
    );
    let (status, refused) = call(
        &router,
        "POST",
        &preview,
        &admin,
        Some(json!({
            "yaml": YAML.replace(
                "given_name:  [source_priority, frequency, completeness]",
                "given_name:  [loudest, completeness]"
            )
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"].as_str().unwrap().contains("loudest"),
        "{refused}"
    );
    let (status, refused) = call(
        &router,
        "POST",
        &preview,
        &admin,
        Some(json!({ "yaml": format!("entity_type: account\n{YAML}") })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("entity type is fixed"),
        "{refused}"
    );
    let (status, _) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/missing/survivorship/preview",
        &admin,
        Some(json!({ "yaml": YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // #1615: the transform preview is steward+ and refuses a source or an
    // attribute the draft does not map before it opens the lake.
    let transforms = format!("{base}/transforms/preview");
    let ask = |source: &str, attribute: &str| json!({ "yaml": YAML, "source": source, "attribute": attribute });
    let (status, _) = call(
        &router,
        "POST",
        &transforms,
        &viewer,
        Some(ask("crm", "email")),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a viewer cannot read raw values"
    );
    let (status, refused) = call(
        &router,
        "POST",
        &transforms,
        &admin,
        Some(ask("erp", "email")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("no source \"erp\""),
        "{refused}"
    );
    let (status, refused) = call(
        &router,
        "POST",
        &transforms,
        &admin,
        Some(ask("crm", "domain")),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("maps no attribute"),
        "{refused}"
    );
    let (status, refused) = call(
        &router,
        "POST",
        &transforms,
        &admin,
        Some(json!({
            "yaml": format!("entity_type: account\n{YAML}"),
            "source": "crm",
            "attribute": "email",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    let (status, _) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/missing/transforms/preview",
        &admin,
        Some(ask("crm", "email")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // --- 3. The publish lands on THIS dataset -------------------------------
    let default_before = std::fs::read_to_string(&default_path).unwrap();
    let edited = YAML.replace("auto_merge: 0.95", "auto_merge: 0.97");
    let (crm2_v, published) = draft_and_publish(&router, &admin, base, &edited).await;
    assert_eq!(published["tier"], "C", "first publish of crm2: {published}");
    assert!(
        std::fs::read_to_string(&second_path)
            .unwrap()
            .contains("auto_merge: 0.97"),
        "crm2's own file carries its config"
    );
    assert_eq!(
        std::fs::read_to_string(&default_path).unwrap(),
        default_before,
        "the default dataset's file is untouched"
    );
    let (_, active) = call(&router, "GET", &format!("{base}/config"), &admin, None).await;
    assert_eq!(active["version"], crm2_v, "{active}");
    let (_, default_active) = call(
        &router,
        "GET",
        "/v1/orgs/acme/datasets/default/config",
        &admin,
        None,
    )
    .await;
    assert_eq!(default_active["version"], default_v, "{default_active}");
    let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
    assert_eq!(
        org.active_config_version,
        Some(default_v),
        "the org mirror follows the default dataset only"
    );
    // A second crm2 publish classifies against crm2's config, not the default's:
    // only the thresholds moved, so tier A.
    let validated = validate(YAML.replace("auto_merge: 0.95", "auto_merge: 0.98")).await;
    assert_eq!(validated["tier"], "A", "{validated}");
    assert_eq!(
        validated["changed_blocks"],
        json!(["thresholds"]),
        "{validated}"
    );

    // --- 4. A store the bug already wrote (#1671) heals at boot -------------
    // Put web's starter back the way the bug left it, and forget that the
    // backfill ran, as on a store that predates it.
    let web_id: String = client
        .query_one(
            "SELECT d.id FROM public.datasets d JOIN public.orgs o ON o.id = d.org_id \
             WHERE o.name = 'acme' AND d.name = 'web'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    client
        .execute(
            "UPDATE public.config_versions SET state = 'draft', tier = NULL, published_at = NULL \
             WHERE dataset_id = $1 AND version = 1",
            &[&web_id],
        )
        .await
        .unwrap();
    client
        .execute(
            "DELETE FROM public.fixups WHERE name = '0010_publish_active_starter_configs'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(web_starter(&router, &admin).await["state"], "draft");
    pg::ensure_schema(&mut client).await.unwrap();
    let healed = web_starter(&router, &admin).await;
    assert_eq!(healed["state"], "published", "{healed}");
    assert_eq!(healed["tier"], "C", "{healed}");
    assert_eq!(
        healed["published_at"], healed["created_at"],
        "published as of when the dataset began pointing at it: {healed}"
    );
    // A real draft is left alone: web's v2 (drafted in phase 1, never
    // published because the dataset was still provisioning) is not active.
    let (_, versions) = call(
        &router,
        "GET",
        "/v1/orgs/acme/datasets/web/config/versions",
        &admin,
        None,
    )
    .await;
    let v2 = versions
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == 2)
        .unwrap_or_else(|| panic!("web has a v2 draft: {versions}"));
    assert_eq!(
        v2["state"], "draft",
        "an inactive draft stays a draft: {v2}"
    );

    check_source_drafts(&router, &customer, &client, &admin, &viewer).await;
    let _ = std::fs::remove_dir_all(&root);
}

async fn check_source_drafts(
    router: &axum::Router,
    customer: &axum::Router,
    db: &tokio_postgres::Client,
    admin: &str,
    viewer: &str,
) {
    let base = "/v1/orgs/acme/datasets/default";
    let path = format!("{base}/source-drafts");
    let config = format!("{base}/config");
    let (status, active) = call(router, "GET", &config, admin, None).await;
    assert_eq!(status, StatusCode::OK, "{active}");
    let (status, sources) = call(customer, "GET", &format!("{base}/sources"), viewer, None).await;
    assert_eq!(status, StatusCode::OK, "{sources}");
    assert_eq!(sources["config_version"], active["version"]);
    let yaml: serde_norway::Value =
        serde_norway::from_str(active["yaml"].as_str().unwrap()).unwrap();
    let declared = yaml["sources"].as_mapping().unwrap();
    let expected: Vec<_> = declared
        .iter()
        .map(|(name, spec)| {
            json!({
                "name": name.as_str().unwrap(), "priority_rank": spec["priority_rank"].as_i64()
            })
        })
        .collect();
    assert_eq!(sources["sources"], json!(expected));
    let first_free = (1..=expected.len() + 1)
        .find(|rank| expected.iter().all(|s| s["priority_rank"] != *rank))
        .unwrap();
    assert_eq!(sources["next_priority_rank"], first_free);
    assert_eq!(
        call(
            customer,
            "GET",
            "/v1/orgs/other/datasets/default/sources",
            viewer,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let mappings: Vec<_> = er_config::canonical_attributes(er_config::EntityType::Person)
        .iter()
        .rev()
        .map(|a| json!({"attribute":a,"column":format!("CSV {a}")}))
        .collect();
    let mut edit = json!({"base_version":active["version"],"name":"new_feed","priority_rank":99,
        "record_id_column":"row_id","updated_at_column":"change_time","date_format":"%Y-%m-%d","mappings":mappings});
    let count_jobs = || async {
        db.query_one("SELECT count(*) FROM public.jobs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0)
    };
    let jobs = count_jobs().await;
    assert_eq!(
        call(customer, "POST", &path, viewer, Some(edit.clone()))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            customer,
            "POST",
            "/v1/orgs/other/datasets/default/source-drafts",
            admin,
            Some(edit.clone())
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (one, two) = tokio::join!(
        call(customer, "POST", &path, admin, Some(edit.clone())),
        call(router, "POST", &path, admin, Some(edit.clone()))
    );
    let mut statuses = [one.0.as_u16(), two.0.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 201], "{one:?} {two:?}");
    assert_eq!(one.1, two.1);
    let saved = one.1;
    assert_eq!(saved["state"], "draft");
    let (status, detail) = call(
        customer,
        "GET",
        &format!("{base}/config/versions/{}", saved["version"]),
        admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let parsed = er_config::load_config_str(detail["yaml"].as_str().unwrap()).unwrap();
    assert!(
        parsed.sources["new_feed"]
            .columns
            .keys()
            .map(String::as_str)
            .eq(
                er_config::canonical_attributes(er_config::EntityType::Person)
                    .iter()
                    .rev()
                    .copied()
            )
    );
    assert_eq!(call(router, "GET", &config, admin, None).await.1, active);
    assert_eq!(count_jobs().await, jobs);
    let mut invalid = edit.clone();
    invalid["mappings"][0] = invalid["mappings"][1].clone();
    assert_eq!(
        call(customer, "POST", &path, admin, Some(invalid)).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut collision = edit.clone();
    collision["priority_rank"] = json!(
        parsed
            .sources
            .values()
            .map(|s| s.priority_rank)
            .min()
            .unwrap()
    );
    assert_eq!(
        call(customer, "POST", &path, admin, Some(collision))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (current, _) = draft_and_publish(router, admin, base, YAML).await;
    let mut stale = edit.clone();
    stale["name"] = json!("another_feed");
    assert_eq!(
        call(customer, "POST", &path, admin, Some(stale)).await.0,
        StatusCode::CONFLICT
    );
    let retry = call(customer, "POST", &path, admin, Some(edit.clone())).await;
    assert_eq!(retry, (StatusCode::OK, saved));
    assert_eq!(
        call(router, "GET", &config, admin, None).await.1["version"],
        current
    );
    edit["base_version"] = json!(current);
    check_activation(router, customer, db, admin, viewer, &edit, base).await;
}

async fn activate(
    router: &axum::Router,
    uri: &str,
    key: &str,
    retry: &str,
    review: &Value,
    csv: &str,
    file_first: bool,
) -> (StatusCode, Value) {
    let file = format!(
        "--activation\r\nContent-Disposition: form-data; name=\"file\"; filename=\"sample.csv\"\r\n\r\n{csv}\r\n"
    );
    let review = format!(
        "--activation\r\nContent-Disposition: form-data; name=\"review\"\r\n\r\n{review}\r\n"
    );
    let body = if file_first {
        format!("{file}{review}")
    } else {
        format!("{review}{file}")
    };
    let response = router
        .clone()
        .oneshot(
            Request::post(uri)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .header("Idempotency-Key", retry)
                .header(
                    header::CONTENT_TYPE,
                    "multipart/form-data; boundary=activation",
                )
                .body(Body::from(format!("{body}--activation--\r\n")))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn check_activation(
    router: &axum::Router,
    customer: &axum::Router,
    db: &tokio_postgres::Client,
    admin: &str,
    viewer: &str,
    edit: &Value,
    base: &str,
) {
    let uri = format!("{base}/source-activations");
    let count = || async {
        db.query_one("SELECT count(*) FROM public.jobs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0)
    };
    let before = count().await;
    assert_eq!(
        activate(router, &uri, admin, "test", edit, "bad\n1\n", false)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(count().await, before);
    let map = edit["mappings"].as_array().unwrap();
    let mut columns = vec!["row_id", "change_time"];
    columns.extend(map.iter().map(|m| m["column"].as_str().unwrap()));
    let mut data = vec!["r1", "2026-12-01"];
    data.extend(map.iter().map(|_| "x"));
    let csv = format!("{}\n{}\n", columns.join(","), data.join(","));
    assert_eq!(
        activate(customer, &uri, viewer, "viewer", edit, &csv, false)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        activate(
            customer,
            &uri.replace("/acme/", "/other/"),
            admin,
            "other",
            edit,
            &csv,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    pg::set_record_allowance(db, "acme", Some(0), Some("free"))
        .await
        .unwrap();
    assert_eq!(
        activate(customer, &uri, admin, "test", edit, &csv, false)
            .await
            .0,
        StatusCode::PAYMENT_REQUIRED
    );
    pg::set_record_allowance(db, "acme", None, None)
        .await
        .unwrap();
    assert_eq!(count().await, before);
    for refused in [
        format!("{csv}{}\n", data.join(",")),
        csv.replace("r1,", " ,"),
        format!(
            "{},unused,unused\n{},a,b\n",
            columns.join(","),
            data.join(",")
        ),
    ] {
        assert_eq!(
            activate(customer, &uri, admin, "test", edit, &refused, false)
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        count().await,
        before,
        "rejected reviews must schedule no work"
    );
    let (first, retry) = tokio::join!(
        activate(router, &uri, admin, "test", edit, &csv, true),
        activate(customer, &uri, admin, "test", edit, &csv, false)
    );
    assert_eq!(first.0, StatusCode::ACCEPTED, "{first:?}");
    assert_eq!(retry, first);
    assert_eq!(count().await, before + 3);
    for job in ["train_job_id", "rebuild_job_id", "sample_job_id"] {
        assert!(first.1[job].is_string(), "{job}");
    }
    let (read, receipt) = call(
        customer,
        "GET",
        &format!("{uri}/{}", first.1["id"].as_str().unwrap()),
        viewer,
        None,
    )
    .await;
    assert_eq!(read, StatusCode::OK);
    assert_eq!(receipt, first.1);
    let (status, sources) = call(customer, "GET", &format!("{base}/sources"), admin, None).await;
    assert_eq!(status, StatusCode::OK);
    let listed = sources["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["name"] == receipt["source"])
        .unwrap();
    assert_eq!(listed["last_activation_id"], receipt["id"]);
    assert_eq!(
        activate(
            customer,
            &uri,
            admin,
            "test",
            edit,
            &csv.replace("r1,", "r2,"),
            true
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        activate(customer, &uri, admin, "new-key", edit, &csv, true)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(count().await, before + 3);
    let receipt_id = receipt["id"].as_str().unwrap();
    assert_eq!(
        call(
            customer,
            "GET",
            &format!("{base}/source-activations/{receipt_id}").replace("/acme/", "/other/"),
            viewer,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    check_activation_order(router, db, admin, base, &receipt).await;
}

/// A later settings change must wait even when the earlier rebuild is sleeping
/// on backoff. Every attempt of the earlier sample reads its accepted version.
async fn check_activation_order(
    router: &axum::Router,
    db: &tokio_postgres::Client,
    admin: &str,
    base: &str,
    receipt: &Value,
) {
    let earlier = receipt["config_version"].as_i64().unwrap();
    let active = call(
        router,
        "GET",
        &format!("{base}/config/versions/{earlier}"),
        admin,
        None,
    )
    .await
    .1;
    let yaml = active["yaml"].as_str().unwrap();
    let replacement = yaml.replace("auto_merge: 0.95", "auto_merge: 0.96");
    assert_ne!(yaml, replacement);
    assert_eq!(
        er_config::load_config_str(yaml).unwrap().sources,
        er_config::load_config_str(&replacement).unwrap().sources
    );
    let (_, later) = draft_and_publish(router, admin, base, &replacement).await;
    let after = later["jobs_enqueued"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_str()
        .unwrap();
    let train = receipt["train_job_id"].as_str().unwrap();
    let rebuild = receipt["rebuild_job_id"].as_str().unwrap();
    let sample = receipt["sample_job_id"].as_str().unwrap();
    let owner = db
        .query_one(
            "SELECT org_id, dataset_id FROM public.jobs WHERE id=$1",
            &[&sample],
        )
        .await
        .unwrap();
    let org_id: String = owner.get(0);
    let ds_id: String = owner.get(1);
    let snapshot =
        er_entities::source_activation::read::config_for_job(db, &org_id, &ds_id, sample)
            .await
            .unwrap();
    assert_eq!(snapshot[0].yaml, yaml);
    // Finish setup work from the preceding phases in this isolated database.
    let group = vec![
        train.to_owned(),
        rebuild.to_owned(),
        sample.to_owned(),
        after.to_owned(),
    ];
    db.execute(
        "UPDATE public.jobs SET state='succeeded' WHERE NOT(id=ANY($1))",
        &[&group],
    )
    .await
    .unwrap();
    assert_eq!(pg::claim(db, 1).await.unwrap().unwrap().id, train);
    pg::mark(db, train, "succeeded").await.unwrap();
    db.execute(
        "UPDATE public.jobs SET not_before=now() + interval '1 hour' WHERE id=$1",
        &[&rebuild],
    )
    .await
    .unwrap();
    assert!(
        pg::claim(db, 1).await.unwrap().is_none(),
        "the sample or later publication overtook the delayed rebuild"
    );
    db.execute(
        "UPDATE public.jobs SET not_before=NULL WHERE id=$1",
        &[&rebuild],
    )
    .await
    .unwrap();
    for expected in [rebuild, sample, after] {
        assert_eq!(pg::claim(db, 1).await.unwrap().unwrap().id, expected);
        pg::mark(db, expected, "succeeded").await.unwrap();
    }
}
