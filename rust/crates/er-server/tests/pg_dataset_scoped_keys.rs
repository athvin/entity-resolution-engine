//! #1670 / #1699: a row keyed by lake-local values belongs to ONE dataset.
//!
//! `pair_labels`, `s3_ingest_cursors` and `entity_links` each declare a
//! `[dataset_id, …]` natural key, but upserted on an org-scoped unique index
//! (`ON CONFLICT (org_id, …)`) whose `DO UPDATE` set `dataset_id` to the
//! incoming row's. Record keys, sources and entity ids are lake-local, so two
//! datasets of one org can hold the same ones. The second dataset to write a
//! key took the first dataset's row: the verdict, cursor or link was rewritten
//! and moved, and the first dataset silently lost it.
//!
//! The phases, one org with two datasets:
//!   1. the same pair labelled in both datasets: two labels, each with its
//!      own verdict, and re-labelling in one corrects only that one;
//!   2. the same link asserted in both: two links;
//!   3. the same source's cursor advanced in both: two cursors;
//!   4. a store that still carries the org-scoped index from the previous
//!      release (the window before the contract half drops it) refuses the
//!      cross-dataset write with a unique violation. It never moves the other
//!      dataset's row;
//!   5. the contract half (fixup 0013) drops the org-scoped indexes from a
//!      store that recorded the expand release, and the collision becomes two
//!      datasets' own rows;
//!   6. a store that skipped the expand release refuses the contract.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).
//!   ER_TEST_PG_DSN='host=localhost port=5432 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_dataset_scoped_keys

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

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

/// `(dataset name, verdict)` of every label on the pair, ordered by dataset.
async fn labels_on(client: &tokio_postgres::Client, a: &str, b: &str) -> Vec<(String, String)> {
    client
        .query(
            "SELECT d.name, l.verdict FROM public.pair_labels l \
             JOIN public.datasets d ON d.id = l.dataset_id \
             WHERE l.rec_a_key = $1 AND l.rec_b_key = $2 ORDER BY d.name",
            &[&a, &b],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect()
}

#[tokio::test]
async fn lake_local_keys_are_unique_per_dataset_not_per_org() {
    let Some(db) = common::fresh_db("dataset_scoped_keys").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let router = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    let root = std::env::temp_dir().join(format!("er_ds_keys_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs",
        "op-secret",
        Some(json!({ "name": "acme", "config_path": root.join("default.yaml").to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, created) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets",
        "op-secret",
        Some(json!({ "name": "web", "config_path": root.join("web.yaml").to_string_lossy() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, issued) = call(
        &router,
        "POST",
        "/v1/orgs/acme/api-keys",
        "op-secret",
        Some(json!({ "role": "steward" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{issued}");
    let steward = issued["key"].as_str().unwrap().to_owned();
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    let dataset_id = |name: &'static str| {
        let dsn = dsn.clone();
        async move {
            let client = pg::connect(&dsn).await.unwrap();
            let org = pg::get_org(&client, "acme").await.unwrap().unwrap();
            pg::get_dataset(&client, &org.id, name)
                .await
                .unwrap()
                .unwrap()
                .id
        }
    };
    let default_id = dataset_id("default").await;
    let web_id = dataset_id("web").await;

    // --- 1. The same pair labelled in both datasets ------------------------
    let label = |ds: &'static str, verdict: &'static str| {
        let router = router.clone();
        let steward = steward.clone();
        async move {
            let (status, body) = call(
                &router,
                "POST",
                &format!("/v1/orgs/acme/datasets/{ds}/labels"),
                &steward,
                Some(json!({ "rec_a_key": "crm:1", "rec_b_key": "crm:2", "verdict": verdict })),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "label in {ds}: {body}");
        }
    };
    label("default", "match").await;
    label("web", "no_match").await;
    assert_eq!(
        labels_on(&client, "crm:1", "crm:2").await,
        [
            ("default".to_owned(), "match".to_owned()),
            ("web".to_owned(), "no_match".to_owned()),
        ],
        "each dataset keeps its own verdict on its own records; the second \
         label must not take the first dataset's row"
    );
    // A correction stays in its dataset.
    label("web", "match").await;
    assert_eq!(
        labels_on(&client, "crm:1", "crm:2").await,
        [
            ("default".to_owned(), "match".to_owned()),
            ("web".to_owned(), "match".to_owned()),
        ]
    );
    label("default", "no_match").await;
    assert_eq!(
        labels_on(&client, "crm:1", "crm:2").await,
        [
            ("default".to_owned(), "no_match".to_owned()),
            ("web".to_owned(), "match".to_owned()),
        ]
    );

    // --- 2. The same link asserted in both ---------------------------------
    for ds in ["default", "web"] {
        let (status, body) = call(
            &router,
            "POST",
            &format!("/v1/orgs/acme/datasets/{ds}/entity-links"),
            &steward,
            Some(json!({
                "parent_entity_id": "ent-household-1",
                "child_entity_id": "ent-person-1",
                "kind": "household",
                "note": ds,
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "link in {ds}: {body}");
    }
    for ds in ["default", "web"] {
        let (status, body) = call(
            &router,
            "GET",
            &format!("/v1/orgs/acme/datasets/{ds}/entities/ent-person-1/links"),
            &steward,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let text = body.to_string();
        assert!(
            text.contains("ent-household-1") && text.contains(&format!("\"note\":\"{ds}\"")),
            "{ds} keeps its own link: {body}"
        );
    }

    // --- 3. The same source's cursor advanced in both -----------------------
    for (ds, object) in [(&default_id, "a/crm/one.csv"), (&web_id, "b/crm/two.csv")] {
        er_entities::s3_ingest_cursor::create::advance(
            &client,
            &er_ids::new_v7(),
            &org_id,
            Some(ds),
            "crm",
            object,
            None,
            1,
            "delivery",
            None,
        )
        .await
        .unwrap();
    }
    for (ds, object) in [(&default_id, "a/crm/one.csv"), (&web_id, "b/crm/two.csv")] {
        let rows = er_entities::s3_ingest_cursor::read::by_org(&client, ds)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "one cursor per dataset");
        assert_eq!(
            rows[0].object_key, object,
            "a dataset's cursor is not another dataset's: the poller reading \
             it would otherwise re-ingest, or skip, the wrong object"
        );
    }

    // --- 4. A store still carrying the previous release's org-scoped index --
    // The expand release cannot drop it: the previous release's upserts name
    // it as their ON CONFLICT target, and blue/green keeps that release
    // serving until cutover. Until the contract half drops it, a collision
    // across datasets is refused. It never moves the other dataset's row.
    client
        .batch_execute(
            "DELETE FROM public.pair_labels; \
             CREATE UNIQUE INDEX pair_labels_org_pair \
               ON public.pair_labels (org_id, rec_a_key, rec_b_key);",
        )
        .await
        .unwrap();
    label("default", "match").await;
    let (status, body) = call(
        &router,
        "POST",
        "/v1/orgs/acme/datasets/web/labels",
        &steward,
        Some(json!({ "rec_a_key": "crm:1", "rec_b_key": "crm:2", "verdict": "no_match" })),
    )
    .await;
    assert!(
        !status.is_success(),
        "with the org-scoped index still present, the collision is refused: {status} {body}"
    );
    assert_eq!(
        labels_on(&client, "crm:1", "crm:2").await,
        [("default".to_owned(), "match".to_owned())],
        "the refused write left the other dataset's label where it was"
    );

    // --- 5. The contract half drops the org-scoped indexes (#1670) ----------
    // A store that recorded the expand release's catalog, still carrying
    // every index the contract removes (phase 4 already restored one), and
    // whose ledger has not run 0013 yet: the shape every live store is in
    // when this release first boots against it. Phases 2 and 3 left a
    // collision in both tables that an org-scoped unique cannot be built
    // over; a live store never holds one, because the index was always there.
    client
        .batch_execute(&format!(
            "DELETE FROM public.s3_ingest_cursors; DELETE FROM public.entity_links; \
             CREATE UNIQUE INDEX IF NOT EXISTS s3_ingest_cursors_org_source \
               ON public.s3_ingest_cursors (org_id, source); \
             CREATE UNIQUE INDEX IF NOT EXISTS entity_links_org_pair_kind \
               ON public.entity_links (org_id, parent_entity_id, child_entity_id, kind); \
             CREATE INDEX IF NOT EXISTS s3_ingest_cursors_dataset \
               ON public.s3_ingest_cursors (dataset_id, source); \
             DELETE FROM public.fixups WHERE name = '{CONTRACT}'; \
             INSERT INTO public.schema_migrations (id, catalog_hash, kind, applied_by) \
               VALUES ('{}', '{EXPAND_CATALOG}', 'verified', 'pg_dataset_scoped_keys');",
            er_ids::new_v7()
        ))
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.schema_migrations (id, catalog_hash, kind, applied_by) \
             VALUES ($1, $2, 'verified', 'pg_dataset_scoped_keys')",
            &[&er_ids::new_v7(), &DATASET_EXPAND_CATALOG],
        )
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    for index in RETIRED_INDEXES {
        assert!(
            index_exists(&client, index).await,
            "{index} survives the pre-cutover expand"
        );
    }
    pg::migrate_contract(&mut client, TEST_IMAGE).await.unwrap();
    for index in RETIRED_INDEXES {
        assert!(
            !index_exists(&client, index).await,
            "{index} is dropped once the store has recorded the expand release"
        );
    }
    for index in [
        "pair_labels_dataset_pair",
        "s3_ingest_cursors_dataset_source",
        "entity_links_dataset_pair_kind",
    ] {
        assert!(index_exists(&client, index).await, "{index} stays");
    }
    // ...and the collision phase 4 refused is now two datasets' own labels.
    label("web", "no_match").await;
    assert_eq!(
        labels_on(&client, "crm:1", "crm:2").await,
        [
            ("default".to_owned(), "match".to_owned()),
            ("web".to_owned(), "no_match".to_owned()),
        ]
    );

    // --- 6. ...and only then -------------------------------------------------
    // The control for phase 5: a store whose history skipped the expand
    // release (a jump from an older catalog) refuses the contract rather than
    // dropping an index an older pod may still name as its ON CONFLICT target.
    client
        .batch_execute(&format!(
            "DELETE FROM public.fixups WHERE name = '{CONTRACT}'; \
             DELETE FROM public.schema_migrations WHERE catalog_hash = '{EXPAND_CATALOG}'; \
             INSERT INTO public.schema_migrations (id, catalog_hash, kind, applied_by) \
               VALUES ('{}', '{}', 'verified', 'pg_dataset_scoped_keys');",
            er_ids::new_v7(),
            "0".repeat(64)
        ))
        .await
        .unwrap();
    match pg::migrate_contract(&mut client, TEST_IMAGE).await {
        Err(pg::SchemaError::ContractNotReady { fixup, after }) => {
            assert_eq!(fixup, CONTRACT);
            assert_eq!(after, EXPAND_CATALOG);
        }
        other => panic!("a store that skipped the expand release must refuse: {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// The contract half's fixup, and the catalog of the expand release it waits
/// for (#1699, merged as 76306d09).
const CONTRACT: &str = "0013_drop_org_scoped_unique_keys";
const TEST_IMAGE: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const EXPAND_CATALOG: &str = "e25bfd292b19ea03d2c44d74853fc2861bd7aa4b50b9c29ca9688c07603046c0";
const DATASET_EXPAND_CATALOG: &str =
    "bbb067f8f6e59817fc972f51e6aa03379b9632bc268f189a7b0377fb06d00f87";

/// The indexes the contract half removes from a live store.
const RETIRED_INDEXES: [&str; 4] = [
    "pair_labels_org_pair",
    "s3_ingest_cursors_org_source",
    "entity_links_org_pair_kind",
    "s3_ingest_cursors_dataset",
];

async fn index_exists(client: &tokio_postgres::Client, name: &str) -> bool {
    client
        .query_one("SELECT to_regclass('public.' || $1) IS NOT NULL", &[&name])
        .await
        .unwrap()
        .get(0)
}
