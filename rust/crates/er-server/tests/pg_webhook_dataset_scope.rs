//! A webhook scoped to one dataset hears only that dataset's events (#1609),
//! behind `ER_TEST_PG_DSN`.
//!
//! The `webhooks.dataset_id` column existed from the start, but registration
//! always wrote NULL and the delivery lookup never read it, so every webhook
//! fired for every dataset in the org: a tenant wiring `accounts` to its CRM
//! received `people`'s runs too, and had no way to say otherwise.
//!
//! Asserts ABSENCE as well as presence throughout: a lookup that ignores the
//! scope returns every subscriber, and a presence-only check passes it.
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg, webhook};
use tower::ServiceExt;

use crate::common;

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
    serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
}

#[tokio::test]
async fn a_dataset_scoped_webhook_hears_only_its_own_dataset() {
    let Some(db) = common::fresh_db("webhookdsscope").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    // One org with two datasets, and a second org that also has an `accounts`.
    for org in ["acme", "globex"] {
        pg::upsert_org_byo(
            &client,
            org,
            &format!("/configs/{org}.yaml"),
            &serde_json::json!({ "ER_CONFIG_PATH": format!("/configs/{org}.yaml") }),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    }
    pg::converge_default_datasets(&mut client).await.unwrap();
    let org_id = pg::org_id_by_name(&client, "acme")
        .await
        .unwrap()
        .expect("acme exists");
    let globex_id = pg::org_id_by_name(&client, "globex")
        .await
        .unwrap()
        .expect("globex exists");
    for (owner, name) in [(&org_id, "accounts"), (&globex_id, "partners")] {
        assert!(
            pg::create_dataset_byo(
                &client,
                owner,
                name,
                None,
                "account",
                &format!("/configs/{name}.yaml"),
                &serde_json::json!({ "ER_CONFIG_PATH": format!("/configs/{name}.yaml") }),
                None,
                None,
                None,
            )
            .await
            .unwrap()
        );
    }
    let people = pg::get_dataset(&client, &org_id, "default")
        .await
        .unwrap()
        .expect("the converged default")
        .id;
    let accounts = pg::get_dataset(&client, &org_id, "accounts")
        .await
        .unwrap()
        .expect("just created")
        .id;
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));

    // ---- registration ------------------------------------------------------
    let register = |body: serde_json::Value| {
        let app = app.clone();
        async move {
            let resp = app
                .oneshot(op(
                    "POST",
                    "/v1/orgs/acme/webhooks",
                    Body::from(body.to_string()),
                ))
                .await
                .unwrap();
            (resp.status(), json_body(resp).await)
        }
    };
    let (status, people_hook) = register(serde_json::json!({
        "url": "https://hooks.example/people",
        "events": ["job.succeeded"],
        "dataset": "default",
    }))
    .await;
    assert_eq!(status, StatusCode::CREATED, "{people_hook}");
    assert_eq!(
        people_hook["dataset"], "default",
        "the scope is echoed by name"
    );
    let people_hook = people_hook["id"].as_str().unwrap().to_string();

    let (status, accounts_hook) = register(serde_json::json!({
        "url": "https://hooks.example/accounts",
        "events": [],
        "dataset": "accounts",
    }))
    .await;
    assert_eq!(status, StatusCode::CREATED, "{accounts_hook}");
    let accounts_hook = accounts_hook["id"].as_str().unwrap().to_string();

    // Org-wide, as every webhook was before: no `dataset` at all.
    let (status, org_hook) = register(serde_json::json!({
        "url": "https://hooks.example/everything",
        "events": ["job.succeeded"],
    }))
    .await;
    assert_eq!(status, StatusCode::CREATED, "{org_hook}");
    assert!(org_hook["dataset"].is_null(), "org-wide is a null scope");
    let org_hook = org_hook["id"].as_str().unwrap().to_string();

    // Refusals. Another org's dataset is not found from here — the name is
    // looked up inside the path's org — and the message is the same one an
    // absent name gets, so it says nothing about what globex holds.
    for (body, expect) in [
        (
            serde_json::json!({ "url": "https://hooks.example/x", "dataset": "ghost" }),
            "no dataset 'ghost'",
        ),
        (
            serde_json::json!({ "url": "https://hooks.example/x", "dataset": "partners" }),
            "no dataset 'partners'",
        ),
        (
            serde_json::json!({ "url": "https://hooks.example/x", "dataset": " " }),
            "omit it",
        ),
    ] {
        let (status, refused) = register(body.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body} must be refused"
        );
        assert!(
            refused["detail"]
                .as_str()
                .is_some_and(|d| d.contains(expect)),
            "{body} should say {expect:?}, said {refused}"
        );
    }
    // The stored column's name is not the request field's. Sent anyway, it is
    // refused rather than ignored: ignoring it would register an org-wide
    // webhook for a caller who believes they scoped one.
    let (status, _) = register(serde_json::json!({
        "url": "https://hooks.example/x",
        "dataset_id": accounts,
    }))
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an unknown field must not silently widen the scope"
    );

    // The listing names each scope.
    let resp = app
        .clone()
        .oneshot(op("GET", "/v1/orgs/acme/webhooks", Body::empty()))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let listed = json_body(resp).await;
    let scope_of = |id: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == id)
            .unwrap_or_else(|| panic!("{id} is listed"))["dataset"]
            .clone()
    };
    assert_eq!(scope_of(&people_hook), "default");
    assert_eq!(scope_of(&accounts_hook), "accounts");
    assert!(scope_of(&org_hook).is_null());
    assert_eq!(
        listed.as_array().unwrap().len(),
        3,
        "no refused registration left a row"
    );

    // ---- delivery targets --------------------------------------------------
    let targets = |dataset: Option<String>| {
        let client = &client;
        let org_id = &org_id;
        async move {
            webhook::emit(
                client,
                org_id,
                dataset.as_deref(),
                "acme",
                "job.succeeded",
                &serde_json::json!({ "job_id": "01TESTJOB0000000000000000" }),
            )
            .await
            .unwrap()
            .into_iter()
            .map(|d| {
                assert_eq!(
                    d.dataset_id, dataset,
                    "each delivery records the dataset its event came from"
                );
                d.webhook_id
            })
            .collect::<BTreeSet<_>>()
        }
    };
    assert_eq!(
        targets(Some(people.clone())).await,
        BTreeSet::from([people_hook.clone(), org_hook.clone()]),
        "people's event reaches people's webhook and the org-wide one — not accounts'"
    );
    assert_eq!(
        targets(Some(accounts.clone())).await,
        BTreeSet::from([accounts_hook.clone(), org_hook.clone()]),
        "accounts' event reaches accounts' webhook and the org-wide one — not people's"
    );
    assert_eq!(
        targets(None).await,
        BTreeSet::from([org_hook.clone()]),
        "an org-level event (no dataset) reaches org-wide webhooks only"
    );

    // The event-type subscription still applies inside the scope: accounts'
    // hook subscribes to everything, people's only to `job.succeeded`.
    let failed = webhook::emit(
        &client,
        &org_id,
        Some(people.as_str()),
        "acme",
        "job.failed",
        &serde_json::json!({ "job_id": "01TESTJOB0000000000000001" }),
    )
    .await
    .unwrap();
    assert!(
        failed.is_empty(),
        "job.failed in people: people's hook is not subscribed, accounts' is the \
         wrong dataset, and the org-wide hook is not subscribed either — got {failed:?}"
    );

    // The same filter is what the write-back pre-check reads, so an
    // `entity.write_back` in accounts finds accounts' subscriber and not people's.
    let write_back = pg::webhooks_for_delivery(
        &client,
        &org_id,
        Some(accounts.as_str()),
        "entity.write_back",
    )
    .await
    .unwrap()
    .into_iter()
    .map(|(id, _, _)| id)
    .collect::<BTreeSet<_>>();
    assert_eq!(write_back, BTreeSet::from([accounts_hook.clone()]));

    // ---- the delivery log --------------------------------------------------
    let resp = app
        .clone()
        .oneshot(op(
            "GET",
            &format!("/v1/orgs/acme/webhooks/deliveries?webhook_id={accounts_hook}"),
            Body::empty(),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let log = json_body(resp).await;
    let rows = log["deliveries"].as_array().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "accounts' hook was queued exactly one event: {log}"
    );
    assert_eq!(rows[0]["dataset_id"], accounts.as_str());
}
