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
    let old_catalog = er_entities::catalog::catalog();
    let mut new_entities: Vec<er_entity_spec::Entity> = old_catalog
        .for_store(er_entity_spec::Store::Postgres)
        .into_iter()
        .cloned()
        .collect();
    let org = new_entities
        .iter_mut()
        .find(|entity| entity.relation == "orgs")
        .unwrap();
    let mut new_column = org
        .columns
        .iter()
        .find(|column| column.name == "drop_root")
        .unwrap()
        .clone();
    new_column.name = "zz_new_release".into();
    new_column.description = "A nullable column introduced by the synthetic new release".into();
    let created_at = org
        .columns
        .iter()
        .position(|column| column.name == "created_at")
        .unwrap();
    org.columns.insert(created_at, new_column);
    let new_catalog = er_entity_spec::Catalog::from_entities(new_entities).unwrap();
    let old_read = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../entities/org/read/list.sql"
    ));
    let new_read = old_read.replace("  created_at,", "  zz_new_release,\n  created_at,");
    assert_ne!(old_read, new_read, "the new statement reads the new column");
    client.query(old_read, &[]).await.unwrap();
    client.query(&new_read, &[]).await.unwrap();

    let relations = er_entity_diff::postgres_relations(&old_catalog);
    let live = er_entity_diff::read_postgres_schema(&client, &relations)
        .await
        .unwrap();
    let old_plan = er_entity_diff::plan_postgres_migration(&old_catalog, &live);
    assert_eq!(old_plan.ahead.len(), 1);
    assert_eq!(verdict(&old_plan), Verdict::Current);
    let new_plan = er_entity_diff::plan_postgres_migration(&new_catalog, &live);
    assert!(
        new_plan
            .ahead
            .iter()
            .all(|item| item.message.contains("column order differs")),
        "the physical append may be positionally ahead, never breaking: {new_plan:#?}"
    );
    assert_eq!(verdict(&new_plan), Verdict::Current);
    let production_plan = pg::complete_migration_plan(&client).await.unwrap();
    assert_ne!(verdict(&production_plan), Verdict::Breaking);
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
