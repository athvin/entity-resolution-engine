//! Two-version expand, cutover, contract and rollback proof over real Postgres.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::migrate_plan::{Verdict, verdict};
use er_server::{AppState, app, pg};
use tower::ServiceExt;

use crate::common;

const NEW_IMAGE: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const OLD_IMAGE: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

async fn old_server(dsn: &str) -> StatusCode {
    let response = app(AppState::with_pg("operator".into(), dsn.into()))
        .oneshot(
            Request::get("/v1/orgs")
                .header(header::AUTHORIZATION, "Bearer operator")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    response.status()
}

#[tokio::test]
async fn two_versions_expand_cutover_contract_and_rollback() {
    let Some(db) = common::fresh_db("two_version").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/tmp/acme.yaml")
        .await
        .unwrap();

    assert_eq!(old_server(&dsn).await, StatusCode::OK);
    client
        .batch_execute("ALTER TABLE public.orgs ADD COLUMN zz_new_release text")
        .await
        .unwrap();
    let old_plan = pg::complete_migration_plan(&client).await.unwrap();
    assert_eq!(old_plan.ahead.len(), 1);
    assert_ne!(verdict(&old_plan), Verdict::Breaking);
    assert_eq!(old_server(&dsn).await, StatusCode::OK);
    assert_eq!(old_server(&dsn).await, StatusCode::OK);

    client
        .execute(
            "INSERT INTO public.jobs (id, org_id, kind, state, image_digest)
             VALUES ('job-two-version', (SELECT id FROM public.orgs WHERE name = 'acme'),
                     'maintain', 'running', $1)",
            &[&OLD_IMAGE],
        )
        .await
        .unwrap();
    let refused = pg::migrate_contract(&mut client, NEW_IMAGE)
        .await
        .unwrap_err();
    assert!(matches!(
        refused,
        pg::SchemaError::BuildNotRetired {
            relation: "jobs",
            ..
        }
    ));
    assert_eq!(
        old_server(&dsn).await,
        StatusCode::OK,
        "rollback before contract restores the old version without schema repair"
    );

    client
        .execute(
            "UPDATE public.jobs SET image_digest = $1 WHERE id = 'job-two-version'",
            &[&NEW_IMAGE],
        )
        .await
        .unwrap();
    pg::migrate_contract(&mut client, NEW_IMAGE).await.unwrap();
    pg::migrate_contract(&mut client, NEW_IMAGE)
        .await
        .expect("the forward-only contract is idempotent");
    assert_eq!(
        old_server(&dsn).await,
        StatusCode::OK,
        "rollback after contract keeps the expanded store and serves forward"
    );

    client
        .batch_execute("DROP TABLE public.webhooks CASCADE")
        .await
        .unwrap();
    let mut planted = pg::complete_migration_plan(&client).await.unwrap();
    planted.mutations.push(er_entity_diff::Mutation {
        phase: er_entity_diff::MutationPhase::AfterReconcile,
        kind: er_entity_diff::MutationKind::Fixup,
        relation: "public.webhooks".into(),
        sql: "-- planted non-additive fixup".into(),
        additive: false,
    });
    assert_eq!(verdict(&planted), Verdict::Breaking);
    let webhooks: bool = client
        .query_one("SELECT to_regclass('public.webhooks') IS NOT NULL", &[])
        .await
        .unwrap()
        .get(0);
    assert!(!webhooks, "the planted refusal never recreated the table");
}
