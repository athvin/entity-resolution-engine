//! Online index definition reconciliation against a real Postgres. One test
//! with sequential phases, per the pg_* file-level rule.

use er_entity_diff::{LivePostgresIndex, normalize_postgres_index_definition};
use er_server::pg;

use crate::common;

async fn live_index(client: &tokio_postgres::Client, name: &str) -> LivePostgresIndex {
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    er_entity_diff::read_postgres_schema(client, &relations)
        .await
        .unwrap()
        .indexes
        .get(name)
        .unwrap_or_else(|| panic!("live index {name}"))
        .clone()
}

async fn assert_declared_indexes_current(client: &tokio_postgres::Client) {
    let catalog = er_entities::catalog::catalog();
    let relations = er_entity_diff::postgres_relations(&catalog);
    let live = er_entity_diff::read_postgres_schema(client, &relations)
        .await
        .unwrap();
    for index in er_entities::schema::POSTGRES_INDEXES {
        let current = live
            .indexes
            .get(index.name)
            .unwrap_or_else(|| panic!("missing {}", index.name));
        assert_eq!(current.relation, index.relation, "{}", index.name);
        assert!(current.valid, "{} is invalid", index.name);
        assert_eq!(
            current.definition,
            normalize_postgres_index_definition(index.sql),
            "{}",
            index.name
        );
    }
}

async fn ddl_for(client: &tokio_postgres::Client, name: &str) -> Vec<String> {
    client
        .query(
            "SELECT command_text FROM public.ddl_log \
             WHERE command_text LIKE $1 ORDER BY id",
            &[&format!("%{name}%")],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn definitions_rebuild_invalid_indexes_recover_and_writes_continue() {
    let Some(db) = common::fresh_db("index_reconciliation").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    assert_declared_indexes_current(&client).await;
    let ordinary_fresh: i64 = client
        .query_one(
            "SELECT count(*) FROM public.schema_migrations \
             WHERE kind = 'applied' AND relation = 'public.orgs_history' \
               AND statement LIKE 'CREATE INDEX IF NOT EXISTS orgs_history_row_id%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(ordinary_fresh, 1, "fresh stores use ordinary CREATE INDEX");
    pg::ensure_event_triggers(&mut client).await.unwrap();

    client
        .batch_execute("DELETE FROM public.ddl_log")
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let no_ddl: i64 = client
        .query_one("SELECT count(*) FROM public.ddl_log", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        no_ddl, 0,
        "every declared index is current after normalization"
    );

    client
        .batch_execute(
            "CREATE INDEX zz_index_expression ON public.orgs (lower(name)) \
             WHERE config_path IS NOT NULL",
        )
        .await
        .unwrap();
    let expression = live_index(&client, "zz_index_expression").await;
    assert_eq!(
        expression.definition,
        normalize_postgres_index_definition(
            "CREATE INDEX zz_index_expression ON public.orgs (lower(name)) \
             WHERE config_path IS NOT NULL"
        )
    );
    pg::ensure_schema(&mut client).await.unwrap();
    assert_eq!(
        live_index(&client, "zz_index_expression").await.relation,
        "orgs",
        "an undeclared index is ahead/operator-owned until removal is approved"
    );

    client
        .batch_execute(
            "DROP INDEX public.orgs_history_changed_at; \
             CREATE TABLE public.zz_index_owner (changed_at timestamptz); \
             CREATE INDEX orgs_history_changed_at ON public.zz_index_owner (changed_at)",
        )
        .await
        .unwrap();
    let collision = pg::ensure_schema(&mut client).await.unwrap_err();
    assert!(matches!(collision, pg::SchemaError::UnsafeIndex { .. }));
    client
        .batch_execute(
            "DROP INDEX public.orgs_history_changed_at; \
             DROP TABLE public.zz_index_owner",
        )
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();

    client
        .batch_execute(
            "DROP INDEX public.jobs_one_active_per_dataset; \
             CREATE INDEX jobs_one_active_per_dataset ON public.jobs (org_id) \
             WHERE state = 'running'",
        )
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    assert_declared_indexes_current(&client).await;
    let changed_ddl = ddl_for(&client, "jobs_one_active_per_dataset").await;
    assert!(
        changed_ddl
            .iter()
            .any(|sql| sql.contains("DROP INDEX CONCURRENTLY")),
        "{changed_ddl:?}"
    );
    assert!(
        changed_ddl
            .iter()
            .any(|sql| sql.contains("CREATE UNIQUE INDEX CONCURRENTLY")),
        "{changed_ddl:?}"
    );

    client
        .batch_execute(
            "INSERT INTO public.orgs (id, name, config_path) \
             VALUES ('org-index-test', 'org-index-test', 'org.yaml'); \
             INSERT INTO public.datasets (id, org_id, name, config_path) \
             VALUES ('dataset-index-test', 'org-index-test', 'default', 'dataset.yaml'); \
             DROP INDEX public.jobs_one_active_per_dataset; \
             INSERT INTO public.jobs (id, org_id, dataset_id, kind, state) \
             VALUES ('job-index-1', 'org-index-test', 'dataset-index-test', 'maintain', 'running'), \
                    ('job-index-2', 'org-index-test', 'dataset-index-test', 'maintain', 'running')",
        )
        .await
        .unwrap();
    let duplicate = client
        .batch_execute(
            "CREATE UNIQUE INDEX CONCURRENTLY jobs_one_active_per_dataset \
             ON public.jobs (dataset_id) \
             WHERE state IN ('dispatching','running','canceling')",
        )
        .await;
    assert!(
        duplicate.is_err(),
        "duplicate rows interrupt the concurrent build"
    );
    assert!(
        !live_index(&client, "jobs_one_active_per_dataset")
            .await
            .valid,
        "the interrupted build leaves an invalid index"
    );
    client
        .batch_execute("DELETE FROM public.jobs WHERE id = 'job-index-2'")
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    assert!(
        live_index(&client, "jobs_one_active_per_dataset")
            .await
            .valid
    );
    let recovery_ddl = ddl_for(&client, "jobs_one_active_per_dataset").await;
    assert!(
        recovery_ddl
            .iter()
            .any(|sql| sql.contains("DROP INDEX CONCURRENTLY")),
        "invalid cleanup is concurrent: {recovery_ddl:?}"
    );

    pg::ensure_schema_with_approved_index_removals(
        &mut client,
        "5s",
        &[("orgs", "zz_index_expression")],
    )
    .await
    .unwrap();
    let removed: Option<String> = client
        .query_one(
            "SELECT to_regclass('public.zz_index_expression')::text",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(removed, None);
    let removal_ddl = ddl_for(&client, "zz_index_expression").await;
    assert!(
        removal_ddl
            .iter()
            .any(|sql| sql.contains("DROP INDEX CONCURRENTLY")),
        "{removal_ddl:?}"
    );
    let removal_ledger: i64 = client
        .query_one(
            "SELECT count(*) FROM public.schema_migrations \
             WHERE kind = 'applied' AND statement LIKE 'DROP INDEX CONCURRENTLY%zz_index_expression%'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(removal_ledger, 1);

    let constraint_name: String = client
        .query_one(
            "SELECT conname FROM pg_constraint \
             WHERE conrelid = 'public.orgs'::regclass AND contype = 'u' LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let refused = pg::ensure_schema_with_approved_index_removals(
        &mut client,
        "5s",
        &[("orgs", &constraint_name)],
    )
    .await
    .unwrap_err();
    assert!(matches!(refused, pg::SchemaError::UnsafeIndex { .. }));

    client
        .batch_execute(
            "INSERT INTO public.orgs_history (row_id, op, changed_at, actor) \
             SELECT 'bulk-' || g, 'insert', now(), 'index-test' \
             FROM generate_series(1, 500000) g; \
             DROP INDEX public.orgs_history_row_id",
        )
        .await
        .unwrap();
    let build = tokio::spawn(async move {
        let mut client = client;
        let result = pg::ensure_schema(&mut client).await;
        (client, result)
    });
    let observer = pg::connect(&dsn).await.unwrap();
    let mut observed_build = false;
    let mut writes = 0;
    while !build.is_finished() {
        let building: i64 = observer
            .query_one(
                "SELECT count(*) FROM pg_stat_progress_create_index \
                 WHERE relid = 'public.orgs_history'::regclass",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        if building > 0 {
            observed_build = true;
            for n in 0..10 {
                observer
                    .execute(
                        "INSERT INTO public.orgs_history (row_id, op, changed_at, actor) \
                         VALUES ($1, 'insert', now(), 'concurrent-writer')",
                        &[&format!("during-build-{n}")],
                    )
                    .await
                    .unwrap();
                writes += 1;
            }
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let (mut client, result) = build.await.unwrap();
    result.unwrap();
    assert!(observed_build, "the test observed the active index build");
    assert_eq!(
        writes, 10,
        "writes succeeded while CREATE INDEX CONCURRENTLY ran"
    );
    assert_declared_indexes_current(&client).await;

    client
        .batch_execute("DELETE FROM public.ddl_log")
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let final_ddl: i64 = client
        .query_one("SELECT count(*) FROM public.ddl_log", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        final_ddl, 0,
        "reconciliation is idempotent after every phase"
    );
}
