//! The browser segment CSV reads a real tenant snapshot and the live tag vocabulary.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use er_server::{AppState, browser_api, pg};
use serde_json::{Value, json};
use std::path::Path;
use tower::ServiceExt;

use crate::common;

const ORIGIN: &str = "https://example.test";

fn seeded_lake(dir: &Path, name: &str, schema: &str, rows: &str) -> (Value, i64) {
    let catalog = dir.join(format!("{name}.ducklake"));
    let data = dir.join(name);
    std::fs::create_dir_all(&data).unwrap();
    let session = er_cli::open_lake(catalog.to_str().unwrap(), data.to_str().unwrap()).unwrap();
    session.execute_batch(schema).unwrap();
    session.execute_batch(rows).unwrap();
    let snapshot = session.snapshot_bounds().unwrap().1;
    (
        json!({"ER_LAKE_CATALOG":catalog,"ER_LAKE_DATA_PATH":data}),
        snapshot,
    )
}

async fn export(app: &Router, path: &str, body: Value, cookie: Option<&str>) -> Response {
    let mut request = Request::post(path)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    app.clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap()
}

async fn csv(response: Response) -> String {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/csv; charset=utf-8"
    );
    String::from_utf8(
        to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn exports_person_and_account_segments_through_the_browser_session() {
    let Some(db) = common::fresh_db("segment_export").await else {
        return;
    };
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the segment export (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let (people, people_snapshot) = seeded_lake(
        dir.path(),
        "people",
        include_str!("../../er-entities/ddl/lake/golden_records.sql"),
        r#"
        INSERT INTO lake.main.golden_records
          (id,given_name,email,phone_e164,addr_postal,birth_date,survivorship_version,assembled_at,created_at,updated_at)
        SELECT 'person-' || lpad(i::VARCHAR, 3, '0'),
          CASE WHEN i = 205 THEN 'Name, "quoted"' ELSE 'Contact' END,
          CASE WHEN i >= 205 THEN 'match-' || i::VARCHAR || '@example.test' WHEN i = 1 THEN '  ' END,
          CASE WHEN i = 205 THEN '+15550100' END,
          CASE WHEN i = 205 THEN '10001' END,
          CASE WHEN i = 205 THEN DATE '1990-01-02' END,
          'fixture', now(), now(), now()
        FROM range(225) r(i)
        "#,
    );
    let (accounts, accounts_snapshot) = seeded_lake(
        dir.path(),
        "accounts",
        include_str!("../../er-entities/ddl/lake/acct_golden_records.sql"),
        r"
        INSERT INTO lake.main.acct_golden_records
          (id,company_name,phone_e164,addr_postal,survivorship_version,assembled_at,created_at,updated_at)
        VALUES ('account-1','Example Account','+15550101','10002','fixture',now(),now(),now())
        ",
    );
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    pg::ensure_org(&client, "alpha", "/configs/people.yaml")
        .await
        .unwrap();
    pg::ensure_org(&client, "beta", "/configs/other.yaml")
        .await
        .unwrap();
    let org = pg::org_id_by_name(&client, "alpha").await.unwrap().unwrap();
    for (name, kind, env) in [
        ("people", "person", people),
        ("accounts", "account", accounts),
    ] {
        assert!(
            pg::create_dataset_byo(
                &client,
                &org,
                name,
                None,
                kind,
                "/configs/people.yaml",
                &env,
                None,
                None,
                None
            )
            .await
            .unwrap()
        );
    }
    let dataset = pg::get_dataset(&client, &org, "people")
        .await
        .unwrap()
        .unwrap();
    for (name, retired) in [("Campaign, priority", false), ("Archived label", true)] {
        let tag = pg::create_tag(&client, &org, name, None, None, "fixture")
            .await
            .unwrap()
            .unwrap();
        assert!(
            pg::apply_tag(
                &client,
                &org,
                Some(&dataset.id),
                &tag.id,
                "entity",
                "person-205",
                "fixture"
            )
            .await
            .unwrap()
        );
        if retired {
            assert!(pg::retire_tag(&client, &org, &tag.id).await.unwrap());
        }
    }
    client.batch_execute("INSERT INTO erweb.users (id,email,display_name) VALUES ('viewer','viewer@example.test','Viewer');
        INSERT INTO erweb.org_members (user_id,org,role) VALUES ('viewer','alpha','viewer');").await.unwrap();
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
        VALUES ('segment-session','viewer',$1,now()+interval '1 hour')",
            &[&pg::hash_secret("fixture-session")],
        )
        .await
        .unwrap();
    let app = browser_api::app(
        AppState::with_pg("operator-test".into(), db.dsn().into()),
        dir.path(),
        browser_api::BrowserConfig {
            origin: ORIGIN.into(),
            asset_dir: None,
            insecure_cookies: false,
            tours: false,
            fixture_tours: false,
            contact_intake: false,
        },
    )
    .unwrap();
    let cookie = Some("er_session=fixture-session");
    let path = "/api/orgs/alpha/datasets/people/segments/export";
    assert_eq!(
        export(&app, path, json!({}), None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        export(
            &app,
            "/api/orgs/beta/datasets/people/segments/export",
            json!({}),
            cookie
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        export(&app, path, json!([]), cookie).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let reply = export(&app, path, json!({"limit":205.0,"require":"email"}), cookie).await;
    assert_eq!(reply.headers()["x-snapshot"], people_snapshot.to_string());
    assert_eq!(
        reply.headers()["x-export-summary"],
        "20 rows with an email; 205 skipped for having none"
    );
    assert_eq!(reply.headers()["x-export-skipped"], "205");
    assert_eq!(
        reply.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"segment-alpha.csv\""
    );
    let person_csv = csv(reply).await;
    assert_eq!(person_csv.lines().count(), 21);
    assert!(
        person_csv
            .lines()
            .nth(1)
            .unwrap()
            .starts_with("person-205,\"Name, \"\"quoted\"\"\",,match-205@example.test,+15550100,")
    );
    assert!(
        person_csv
            .lines()
            .nth(1)
            .unwrap()
            .ends_with("10001,1990-01-02,\"Campaign, priority\"")
    );
    assert!(!person_csv.contains("Archived label"));
    let bounded = export(&app, path, json!({"limit":1,"require":"email"}), cookie).await;
    assert_eq!(bounded.headers()["x-export-skipped"], "26");
    assert_eq!(csv(bounded).await.lines().count(), 1);
    let searched = export(&app, path, json!({"q":"match-205@example.test"}), cookie).await;
    assert_eq!(searched.headers()["x-export-summary"], "1 rows");
    assert_eq!(csv(searched).await.lines().count(), 2);

    let account = export(
        &app,
        "/api/orgs/alpha/datasets/accounts/segments/export",
        json!({"require":"phone"}),
        cookie,
    )
    .await;
    assert_eq!(
        account.headers()["x-snapshot"],
        accounts_snapshot.to_string()
    );
    assert_eq!(
        account.headers()["x-export-summary"],
        "1 rows, all with a phone"
    );
    assert_eq!(
        csv(account).await.lines().nth(1).unwrap(),
        "account-1,,,,+15550101,,,,,,10002,,"
    );
}
