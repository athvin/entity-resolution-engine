//! Connections as one object for every provider (#1604), over the real
//! Postgres backend (behind `ER_TEST_PG_DSN`).
//!
//! What this pins, in order: the Salesforce body this route took before
//! connections were generic is still accepted and answered in its original
//! shape; an S3 connection registers with validated settings and a generated
//! external id; both list, read and patch through one shape that never carries
//! a credential; another org's connection is a 404 and a viewer's write a 403;
//! the test endpoint records its outcome without secret material; a connection
//! an extract schedule pulls through cannot be deleted out from under it; and a
//! Salesforce connection that predates the generic object is adopted under its
//! own id.
//!
//! `pg_connections.rs` keeps the Salesforce-specific half (the URL guard on
//! registration, the extract preconditions). ONE test with sequential phases
//! (the file-level rule `pg_serial.rs` checks).

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, app, pg};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::common;

const DEFAULT_YAML: &str = include_str!("../../er-config/tests/fixtures/default.yaml");

/// A value that must never appear in any response body after the create.
const SECRET: &str = "SECRET-SENTINEL-77a1";

fn req(method: &str, uri: &str, bearer: &str, body: Option<Value>) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {bearer}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
        .unwrap()
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    bearer: &str,
    body: Option<Value>,
) -> (StatusCode, String) {
    let resp = app
        .clone()
        .oneshot(req(method, uri, bearer, body))
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

async fn api_key(app: &axum::Router, org: &str, role: &str) -> String {
    let (status, text) = call(
        app,
        "POST",
        &format!("/v1/orgs/{org}/api-keys"),
        "op-secret",
        Some(json!({ "role": role })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    parse(&text)["key"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn connections_are_one_object_for_every_provider() {
    let Some(db) = common::fresh_db("connectionsgeneric").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    let tmp = std::env::temp_dir().join(format!("er_conn_generic_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let app = app(AppState::with_pg("op-secret".to_string(), dsn.clone()));
    for org in ["acme", "globex"] {
        std::fs::create_dir_all(tmp.join(org).join("drop")).unwrap();
        let (status, text) = call(
            &app,
            "POST",
            "/v1/orgs",
            "op-secret",
            Some(json!({
                "name": org,
                "config_path": tmp.join(org).join("config.yaml").to_string_lossy(),
                "drop_root": tmp.join(org).join("drop").to_string_lossy(),
            })),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{text}");
    }
    let admin = api_key(&app, "acme", "admin").await;
    let viewer = api_key(&app, "acme", "viewer").await;
    let globex_admin = api_key(&app, "globex", "admin").await;

    // ---- the Salesforce body from before #1604, answered in its own shape ----
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(json!({
            "name": "crm",
            "instance_url": "https://acme.my.salesforce.example",
            "client_id": "consumer-key",
            "client_secret": SECRET,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    assert!(!text.contains(SECRET), "the 201 never carries the secret");
    let legacy = parse(&text);
    let mut keys: Vec<&str> = legacy
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "active",
            "api_version",
            "auth_kind",
            "id",
            "instance_url",
            "name"
        ],
        "the original response shape, exactly: a client written against it sees no change"
    );
    let crm_id = legacy["id"].as_str().unwrap().to_string();

    // ---- an S3 connection ----
    let s3_body = json!({
        "name": "drops",
        "provider": "s3",
        "display_name": "Nightly drops",
        "settings": {
            "bucket": "acme-drops",
            "prefix": "crm/",
            "region": "us-east-1",
            "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
        },
    });
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(s3_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let s3 = parse(&text);
    let drops_id = s3["id"].as_str().unwrap().to_string();
    assert_eq!(s3["provider"], "s3");
    assert_eq!(
        s3["directions"],
        json!(["ingress", "egress"]),
        "defaults to all it carries"
    );
    assert!(
        s3["instance_url"].is_null(),
        "the Salesforce fields are null on S3"
    );
    let external_id = s3["settings"]["external_id"].as_str().unwrap().to_string();
    assert!(
        external_id.starts_with("er-"),
        "the external id is generated and SHOWN — the customer's trust policy needs it"
    );

    // Refusals, each naming its reason. No row may result from any of them.
    for (body, expect, why) in [
        (
            json!({ "name": "x", "provider": "sftp" }),
            "not supported",
            "an unknown provider",
        ),
        (
            json!({ "name": "x", "provider": "s3", "settings": { "bucket": "b-ok", "region": "x.evil#", "role_arn": "arn:aws:iam::123456789012:role/r" } }),
            "region",
            "a region that could steer the endpoint host",
        ),
        (
            json!({ "name": "x", "provider": "s3", "client_secret": "s", "settings": s3_body["settings"] }),
            "salesforce",
            "a credential field on a provider that takes none",
        ),
        (
            json!({ "name": "x", "provider": "salesforce", "settings": {}, "instance_url": "https://a.example", "client_id": "c", "client_secret": "s" }),
            "top level",
            "Salesforce settings in the generic slot",
        ),
        (
            json!({ "name": "x", "provider": "s3", "directions": ["sideways"], "settings": s3_body["settings"] }),
            "direction",
            "an unknown direction",
        ),
        (
            json!({ "name": "x", "provider": "s3", "settings": s3_body["settings"], "access_key": "AKIA" }),
            "",
            "an unknown top-level field",
        ),
    ] {
        let (status, text) = call(
            &app,
            "POST",
            "/v1/orgs/acme/connections",
            &admin,
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{why}: {text}");
        assert!(text.contains(expect), "{why} should say {expect:?}: {text}");
    }
    // A name is unique across providers.
    let mut twin = s3_body.clone();
    twin["name"] = json!("crm");
    let (status, _) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(twin),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // ---- list and read: one shape, no credential ----
    let (status, text) = call(&app, "GET", "/v1/orgs/acme/connections", &viewer, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !text.contains(SECRET) && !text.contains("client_secret"),
        "{text}"
    );
    let listed = parse(&text);
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
    let sf_item = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == crm_id.as_str())
        .unwrap();
    assert_eq!(sf_item["provider"], "salesforce");
    assert_eq!(
        sf_item["instance_url"],
        "https://acme.my.salesforce.example"
    );
    assert_eq!(
        sf_item["settings"]["instance_url"],
        "https://acme.my.salesforce.example"
    );
    assert_eq!(sf_item["directions"], json!(["ingress", "egress"]));
    let (status, text) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{drops_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(parse(&text)["display_name"], "Nightly drops");

    // ---- isolation and roles ----
    // Another org's key on this org's path: the cross-org 404, not a 403.
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{drops_id}"),
        &globex_admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // This org's connection id under another org's path: absent there.
    for (method, suffix, body) in [
        ("GET", "", None),
        ("PATCH", "", Some(json!({ "display_name": "mine now" }))),
        ("POST", "/test", None),
        ("DELETE", "", None),
    ] {
        let (status, text) = call(
            &app,
            method,
            &format!("/v1/orgs/globex/connections/{drops_id}{suffix}"),
            &globex_admin,
            body,
        )
        .await;
        if method == "DELETE" {
            // DELETE is idempotent and reports, rather than 404s, an absent id.
            assert_eq!(parse(&text)["deleted"], false, "{text}");
        } else {
            assert_eq!(status, StatusCode::NOT_FOUND, "{method}{suffix}: {text}");
        }
    }
    // A viewer reads but never writes.
    for (method, suffix, body) in [
        ("POST", String::new(), Some(s3_body.clone())),
        (
            "PATCH",
            format!("/{drops_id}"),
            Some(json!({ "display_name": "v" })),
        ),
        ("POST", format!("/{drops_id}/test"), None),
        ("DELETE", format!("/{drops_id}"), None),
    ] {
        let (status, _) = call(
            &app,
            method,
            &format!("/v1/orgs/acme/connections{suffix}"),
            &viewer,
            body,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "viewer {method}{suffix}");
    }

    // ---- patch ----
    let (status, text) = call(
        &app,
        "PATCH",
        &format!("/v1/orgs/acme/connections/{drops_id}"),
        &admin,
        Some(json!({
            "directions": ["ingress"],
            "settings": {
                "bucket": "acme-drops",
                "prefix": "crm/v2/",
                "region": "us-east-1",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let patched = parse(&text);
    assert_eq!(patched["directions"], json!(["ingress"]));
    assert_eq!(patched["settings"]["prefix"], "crm/v2/");
    assert_eq!(
        patched["settings"]["external_id"],
        external_id.as_str(),
        "a patch that omits the external id keeps the one the trust policy names"
    );
    assert_eq!(
        patched["display_name"], "Nightly drops",
        "untouched fields stay"
    );
    let (status, text) = call(
        &app,
        "PATCH",
        &format!("/v1/orgs/acme/connections/{crm_id}"),
        &admin,
        Some(json!({ "settings": { "instance_url": "https://other.example" } })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{text}");

    // ---- test: the outcome is recorded, and carries no secret ----
    // The instance does not resolve (`.example`), so the token request fails
    // in transport — the path a wrong My Domain takes.
    let (status, text) = call(
        &app,
        "POST",
        &format!("/v1/orgs/acme/connections/{crm_id}/test"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(
        !text.contains(SECRET),
        "a test result never carries the secret: {text}"
    );
    let tested = parse(&text);
    assert_eq!(tested["ok"], false, "{tested}");
    assert!(tested["detail"].as_str().is_some_and(|d| !d.is_empty()));
    let (_, text) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{crm_id}"),
        &viewer,
        None,
    )
    .await;
    let health = parse(&text);
    assert_eq!(health["last_check_ok"], false);
    assert!(health["last_checked_at"].is_string(), "{health}");
    assert!(!text.contains(SECRET));
    // ...and neither does the audit row the test wrote.
    let detail: String = client
        .query_one(
            "SELECT detail::text FROM public.audit_log WHERE action = 'connection.test'",
            &[],
        )
        .await
        .expect("the test wrote its audit row")
        .get(0);
    assert!(!detail.contains(SECRET), "{detail}");

    // ---- delete: refused while an extract schedule pulls through it ----
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/config/versions",
        &admin,
        Some(json!({ "yaml": DEFAULT_YAML })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let version = parse(&text)["version"].as_i64().unwrap();
    let (status, text) = call(
        &app,
        "POST",
        &format!("/v1/orgs/acme/datasets/default/config/versions/{version}/publish"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/datasets/default/schedules",
        &admin,
        Some(json!({
            "kind": "extract",
            "cron": "0 * * * *",
            "params": { "connection_id": &crm_id, "object": "Contact", "source": "crm" },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let schedule_id = parse(&text)["id"].as_str().unwrap().to_string();
    let (status, text) = call(
        &app,
        "DELETE",
        &format!("/v1/orgs/acme/connections/{crm_id}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{text}");
    assert!(
        text.contains(&schedule_id) && text.contains("default"),
        "the 409 names what uses it, and where: {text}"
    );
    let (status, _) = call(
        &app,
        "DELETE",
        &format!("/v1/orgs/acme/datasets/default/schedules/{schedule_id}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, text) = call(
        &app,
        "DELETE",
        &format!("/v1/orgs/acme/connections/{crm_id}"),
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(parse(&text)["deleted"], true);
    let (status, _) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{crm_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "retired reads as absent");
    let org_id = pg::org_id_by_name(&client, "acme").await.unwrap().unwrap();
    assert!(
        pg::salesforce_connection_credential(&client, &org_id, &crm_id)
            .await
            .unwrap()
            .is_none(),
        "retiring the connection retires its Salesforce credential with it"
    );
    // The name is free again once its holder is retired.
    let mut reuse = s3_body.clone();
    reuse["name"] = json!("crm");
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(reuse),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");

    // ---- adoption: a Salesforce connection from before the generic object ----
    let old_id = er_ids::new_v7();
    er_entities::salesforce_connection::create::create(
        &client,
        &old_id,
        &org_id,
        "legacy",
        "https://legacy.my.salesforce.example",
        "client_credentials",
        "k",
        SECRET,
        "v61.0",
    )
    .await
    .unwrap();
    let (_, text) = call(&app, "GET", "/v1/orgs/acme/connections", &viewer, None).await;
    assert!(!text.contains(&old_id), "not adopted yet: {text}");
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap(); // and idempotent
    let (_, text) = call(&app, "GET", "/v1/orgs/acme/connections", &viewer, None).await;
    let adopted = parse(&text)
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["id"] == old_id.as_str())
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(adopted.len(), 1, "adopted once, under its own id: {text}");
    assert_eq!(adopted[0]["provider"], "salesforce");
    assert_eq!(adopted[0]["api_version"], "v61.0");
    assert!(!text.contains(SECRET));

    // ---- the confused deputy (#1767) ----
    // The external id is what stops one tenant making this system assume
    // another tenant's role, and it only does that while THIS SYSTEM chooses
    // it. So no caller may set one, and a role is assumed only with an id this
    // system generated and no other connection holds.
    let victim_body = json!({
        "name": "victim",
        "provider": "s3",
        "settings": {
            "bucket": "acme-victim",
            "region": "us-east-1",
            "role_arn": "arn:aws:iam::210987654321:role/acme-ingest",
        },
    });
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(victim_body.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let victim = parse(&text);
    let victim_id = victim["id"].as_str().unwrap().to_string();
    let victim_external = victim["settings"]["external_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Another tenant names the victim's role AND the victim's external id.
    // Refused, naming the field, and nothing is created.
    let mut copycat_body = victim_body.clone();
    copycat_body["name"] = json!("copycat");
    copycat_body["settings"]["external_id"] = json!(victim_external);
    let (_, before) = call(
        &app,
        "GET",
        "/v1/orgs/globex/connections",
        &globex_admin,
        None,
    )
    .await;
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/globex/connections",
        &globex_admin,
        Some(copycat_body.clone()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "a caller-supplied external id is the confused deputy: {text}"
    );
    assert!(
        text.contains("settings.external_id"),
        "names the field: {text}"
    );
    let (_, after) = call(
        &app,
        "GET",
        "/v1/orgs/globex/connections",
        &globex_admin,
        None,
    )
    .await;
    assert_eq!(before, after, "no row results from the refusal");

    // A patch cannot set or change it either, even to the value it holds.
    for supplied in [victim_external.as_str(), "er-chosen-by-the-caller"] {
        let mut patch = victim_body["settings"].clone();
        patch["external_id"] = json!(supplied);
        let (status, text) = call(
            &app,
            "PATCH",
            &format!("/v1/orgs/acme/connections/{victim_id}"),
            &admin,
            Some(json!({ "settings": patch })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{supplied}: {text}"
        );
        assert!(text.contains("settings.external_id"), "{text}");
    }
    let (_, text) = call(
        &app,
        "GET",
        &format!("/v1/orgs/acme/connections/{victim_id}"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(
        parse(&text)["settings"]["external_id"],
        victim_external.as_str()
    );

    // Rows written before the API refused a caller's id: a copy of the
    // victim's, and a short id the customer chose. Seeded directly, the way
    // the API stored them until #1767.
    copycat_body["settings"]
        .as_object_mut()
        .unwrap()
        .remove("external_id");
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/globex/connections",
        &globex_admin,
        Some(copycat_body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let copycat_id = parse(&text)["id"].as_str().unwrap().to_string();
    let mut weak_body = victim_body.clone();
    weak_body["name"] = json!("weak");
    let (status, text) = call(
        &app,
        "POST",
        "/v1/orgs/acme/connections",
        &admin,
        Some(weak_body),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text}");
    let weak_id = parse(&text)["id"].as_str().unwrap().to_string();
    for (id, external) in [
        (copycat_id.as_str(), victim_external.as_str()),
        (weak_id.as_str(), "acme-prod"),
    ] {
        client
            .execute(
                "UPDATE public.connections \
                 SET settings = jsonb_set(settings, '{external_id}', to_jsonb($1::text)) \
                 WHERE id = $2",
                &[&external, &id],
            )
            .await
            .unwrap();
    }

    // Neither is ever used to assume a role: each test is refused before STS
    // is asked, with the reason and the way out. The victim's own connection
    // shares the copied id, so it is refused too until it is recreated.
    for (org, key, id, reason) in [
        ("globex", &globex_admin, &copycat_id, "another connection"),
        ("acme", &admin, &victim_id, "another connection"),
        ("acme", &admin, &weak_id, "not one this system generated"),
    ] {
        let (status, text) = call(
            &app,
            "POST",
            &format!("/v1/orgs/{org}/connections/{id}/test"),
            key,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let tested = parse(&text);
        assert_eq!(tested["ok"], false, "{tested}");
        let detail = tested["detail"].as_str().unwrap_or_default();
        assert!(
            detail.contains(reason) && detail.contains("refused"),
            "{org}/{id} must be refused for {reason:?} before any AWS call: {detail}"
        );
        assert!(
            !detail.contains("could not list"),
            "the role was never assumed: {detail}"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
