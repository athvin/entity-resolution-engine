//! The deploy's tenant sweep end to end (gated on BOTH `ER_TEST_PG_DSN` and
//! `DEDUPE_E2E_DUCKLAKE=1`): `migrate-tenants` enqueues one `lake_migrate` job
//! per active org, the dispatcher reconciles each lake and records its position,
//! and the report says `migrated`, then `current`, then `breaking` once a lake
//! has been retyped behind the reconciler's back — the job-start reconcile is
//! what every other lake kind runs too, so this is also the proof that a lake
//! job refuses to run against a table it does not fit. Run with:
//!   ER_TEST_PG_DSN='...' DEDUPE_E2E_DUCKLAKE=1 \
//!     cargo test -p er-server --test pg_migrate_tenants
//!
//! The reconciliation and busy-queue phases share one database and run serially.

use std::time::Duration;

use er_server::{pg, schema};

use crate::common;
use crate::executor_harness;

async fn oid(client: &tokio_postgres::Client, name: &str) -> String {
    pg::org_id_by_name(client, name)
        .await
        .expect("org lookup")
        .expect("org exists")
}

#[tokio::test]
async fn the_sweep_reconciles_every_active_tenant_and_reports_it() {
    let Some(db) = common::fresh_db("migrate_tenants").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    if std::env::var("DEDUPE_E2E_DUCKLAKE").as_deref() != Ok("1") {
        eprintln!("skipping the tenant sweep test (set DEDUPE_E2E_DUCKLAKE=1 to run)");
        return;
    }
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let client = &client;

    // Two orgs: one active with a fresh local lake, one suspended (skipped).
    let tmp = std::env::temp_dir().join(format!("er_sweep_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("data")).unwrap();
    let catalog = tmp.join("catalog.ducklake").to_string_lossy().into_owned();
    let data_path = tmp.join("data").to_string_lossy().into_owned();
    pg::ensure_org(client, "acme", "/configs/acme.yaml")
        .await
        .unwrap();
    pg::ensure_org(client, "dormant", "/configs/dormant.yaml")
        .await
        .unwrap();
    let acme = oid(client, "acme").await;
    let lake_env = serde_json::json!({"ER_LAKE_CATALOG": catalog, "ER_LAKE_DATA_PATH": data_path});
    pg::merge_org_env(client, "acme", &lake_env).await.unwrap();
    // The handlers fan org-env mutations out to every dataset env
    // (`PATCH /resources` does both calls); below the HTTP layer the test does
    // the same, or the dataset-scoped sweep job reads an env with no lake.
    pg::merge_dataset_envs(client, &acme, &lake_env)
        .await
        .unwrap();
    pg::set_org_state(client, "dormant", "suspended", "active")
        .await
        .unwrap();

    // The sweep's jobs run through the executor, like every other kind. This
    // test used to pass `None` for the executor and let the job fall through to
    // the legacy in-process arm; with that arm deleted (#645) a dispatcher
    // without an executor claims nothing at all, deliberately, so the sweep
    // needs a real one.
    let mut harness = executor_harness::Harness::start(&dsn, tmp.clone()).await;

    // ---- phase 1: a fresh lake is migrated ---------------------------------
    let session = er_cli::open_lake(&catalog, &data_path).unwrap();
    drop(session);
    let planned = schema::plan_tenant_migrations(client).await.unwrap();
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].outcome, "expand", "{planned:?}");
    assert!(!planned[0].failed());

    let jobs = schema::enqueue_tenant_migrations(client).await.unwrap();
    assert_eq!(jobs.len(), 1, "only the active org is swept: {jobs:?}");
    assert_eq!(jobs[0].0, "acme/default");
    assert_eq!(jobs[0].1.kind, schema::LAKE_MIGRATE_KIND);
    let first_job_id = jobs[0].1.id.clone();
    let _ = harness
        .run_to_settlement(client, &jobs[0].1.org_id, &jobs[0].1.id)
        .await;
    let report = schema::wait_for_tenant_migrations(client, &jobs, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(report.len(), 1);
    assert_eq!(report[0].org, "acme/default");
    assert_eq!(report[0].outcome, "migrated", "{report:?}");
    assert!(!report[0].failed());
    assert!(
        report[0].detail.contains("lake.main.raw_records"),
        "{report:?}"
    );
    let states = er_entities::tenant_schema_state::read::list(client)
        .await
        .unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].org_id, acme);
    assert_eq!(states[0].catalog_hash, schema::lake_catalog_hash());

    // ---- phase 2: a current lake reports current, and no second ledger row -
    let planned = schema::plan_tenant_migrations(client).await.unwrap();
    assert_eq!(planned[0].outcome, "current", "{planned:?}");
    let jobs = schema::enqueue_tenant_migrations(client).await.unwrap();
    assert_ne!(
        jobs[0].1.id, first_job_id,
        "a terminal generation does not disable the next drift sweep"
    );
    let _ = harness
        .run_to_settlement(client, &jobs[0].1.org_id, &jobs[0].1.id)
        .await;
    let report = schema::wait_for_tenant_migrations(client, &jobs, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(report[0].outcome, "current", "{report:?}");
    let session = er_cli::open_lake(
        &tmp.join("catalog.ducklake").to_string_lossy(),
        &tmp.join("data").to_string_lossy(),
    )
    .unwrap();
    let verified = session
        .connection()
        .query_row(
            "SELECT count(*) FROM lake.main.schema_migrations WHERE kind = 'verified'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap();
    assert_eq!(
        verified, 0,
        "a migrated lake needs no verified row for the same version"
    );

    // ---- phase 3: a retyped lake column is breaking: the job fails, the ---
    //      report says so, and a run_all against that lake fails the same way
    session
        .connection()
        .execute_batch("ALTER TABLE lake.main.runs ALTER COLUMN snapshot_start TYPE DOUBLE;")
        .unwrap();
    // Force the retype to DISK, by DETACHING the lake rather than checkpointing.
    //
    // The reconcile now runs in a task pod — its own process — so it reads the
    // catalog from the file, where the legacy in-process arm inherited this
    // process's cached view of it. A bare `CHECKPOINT` is not enough: it
    // checkpoints the in-memory database this session is rooted in, not the
    // attached DuckLake metadata file the retype actually lands in.
    session.connection().execute_batch("DETACH lake;").unwrap();
    drop(session);
    let planned = schema::plan_tenant_migrations(client).await.unwrap();
    assert_eq!(planned[0].outcome, "breaking", "{planned:?}");
    assert!(planned[0].failed());
    assert!(planned[0].detail.contains("snapshot_start"), "{planned:?}");

    let jobs = schema::enqueue_tenant_migrations(client).await.unwrap();
    let _ = harness
        .run_to_settlement(client, &jobs[0].1.org_id, &jobs[0].1.id)
        .await;
    let report = schema::wait_for_tenant_migrations(client, &jobs, Duration::from_secs(30))
        .await
        .unwrap();
    assert_eq!(report[0].outcome, "breaking", "{report:?}");
    assert!(report[0].failed());
    assert!(
        report[0].detail.contains("ERR_SCHEMA_BREAKING"),
        "{report:?}"
    );
    assert!(report[0].detail.contains("snapshot_start"), "{report:?}");
    let job = pg::get_job(client, &acme, &report[0].job_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        job.state, "failed",
        "a breaking schema is terminal, not retried"
    );
    // `data`, where the legacy arm said `internal`. The class changed with the
    // classifier, not with the behaviour: `internal` was `pg::FailureClass`'s
    // UNCLASSIFIED DEFAULT, and the rules that moved to the executor boundary
    // call a schema mismatch what it is. Terminality — which is what the
    // assertion above is actually about — is unchanged: `data` maps to
    // `StageFailure` and is not in the retryable set.
    assert_eq!(job.error_class.as_deref(), Some("data"));

    let run = pg::enqueue(
        client,
        &acme,
        None,
        "lake_maintain",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let _ = harness.run_to_settlement(client, &acme, &run.id).await;
    let run = pg::get_job(client, &acme, &run.id).await.unwrap().unwrap();
    assert_eq!(run.state, "failed", "every lake job reconciles first");
    assert!(
        run.error_detail
            .as_deref()
            .unwrap_or_default()
            .contains("ERR_SCHEMA_BREAKING"),
        "{run:?}"
    );

    let text = schema::render_report(&report);
    assert!(text.contains("acme"), "{text}");
    assert!(text.contains("breaking"), "{text}");

    a_running_customer_job_defers_the_sweep_without_failing(client).await;

    let _ = std::fs::remove_dir_all(&tmp);
}

async fn a_running_customer_job_defers_the_sweep_without_failing(client: &tokio_postgres::Client) {
    pg::set_org_state(client, "acme", "suspended", "active")
        .await
        .unwrap();
    pg::ensure_org(client, "busy", "/configs/busy.yaml")
        .await
        .unwrap();
    let org = oid(client, "busy").await;
    let default = pg::default_dataset_id(client, &org)
        .await
        .unwrap()
        .expect("the default dataset");
    assert!(
        pg::create_dataset_byo(
            client,
            &org,
            "second",
            None,
            "person",
            "/configs/acme/second.yaml",
            &serde_json::json!({}),
            None,
            None,
            None,
        )
        .await
        .unwrap()
    );

    let running = pg::enqueue(
        client,
        &org,
        Some(&default),
        "run_all_full",
        0,
        Some("customer-long-run"),
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let claimed = pg::claim(client, 1)
        .await
        .unwrap()
        .expect("the customer job claims");
    assert_eq!(claimed.id, running.id);
    client
        .execute(
            "UPDATE public.jobs SET state = 'running' WHERE id = $1",
            &[&running.id],
        )
        .await
        .unwrap();

    let jobs = schema::enqueue_tenant_migrations(client).await.unwrap();
    assert_eq!(jobs.len(), 2, "both datasets have a migration: {jobs:?}");
    for (_, job) in &jobs {
        assert!(job.priority < 0, "customer work claims first: {job:?}");
        assert!(
            job.idempotency_key
                .as_deref()
                .is_some_and(|key| key.starts_with("lake-migrate:")),
            "{job:?}"
        );
    }
    let repeated = schema::enqueue_tenant_migrations(client).await.unwrap();
    assert_eq!(
        repeated.iter().map(|(_, job)| &job.id).collect::<Vec<_>>(),
        jobs.iter().map(|(_, job)| &job.id).collect::<Vec<_>>(),
        "a retry reuses each active migration"
    );
    assert!(
        pg::claim(client, 1).await.unwrap().is_none(),
        "the running customer job holds the org's default cap"
    );

    let report = schema::wait_for_tenant_migrations(client, &jobs, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(report.len(), 2);
    for row in &report {
        assert_eq!(row.outcome, "busy", "{row:?}");
        assert!(!row.failed(), "busy must not roll back a release: {row:?}");
    }
}
