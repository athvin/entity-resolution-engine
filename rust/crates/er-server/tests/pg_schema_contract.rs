//! Destructive schema work is post-retire and gated on observed worker builds.
//! One sequential live test, per the pg_* file-level rule.

use er_server::pg;

use crate::common;

const NEW: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
const OLD: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

#[tokio::test]
async fn old_workers_refuse_before_contract_and_current_workers_converge() {
    let Some(db) = common::fresh_db("schema_contract").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    client
        .batch_execute(
            "INSERT INTO public.orgs (id, name, config_path) \
             VALUES ('org-contract', 'org-contract', 'org.yaml'); \
             INSERT INTO public.datasets (id, org_id, name, config_path) \
             VALUES ('dataset-contract', 'org-contract', 'default', 'dataset.yaml'); \
             INSERT INTO public.jobs \
                (id, org_id, dataset_id, kind, state, image_digest) \
             VALUES ('job-contract', 'org-contract', 'dataset-contract', 'maintain', \
                     'running', 'sha256:2222222222222222222222222222222222222222222222222222222222222222'); \
             INSERT INTO public.task_instances \
                (id, org_id, dataset_id, job_id, task_id, seq, live, state, image_digest) \
             VALUES ('task-contract', 'org-contract', 'dataset-contract', 'job-contract', \
                     'maintain', 0, true, 'queued', NULL); \
             CREATE UNIQUE INDEX jobs_one_active_per_org ON public.jobs (org_id) \
             WHERE state IN ('dispatching','running','canceling'); \
             ALTER TABLE public.orgs ADD CONSTRAINT orgs_contract_probe \
             CHECK (name <> '') NOT VALID",
        )
        .await
        .unwrap();

    let old_job = pg::migrate_contract(&mut client, NEW).await.unwrap_err();
    assert!(matches!(
        old_job,
        pg::SchemaError::BuildNotRetired {
            relation: "jobs",
            ..
        }
    ));
    client
        .execute(
            "UPDATE public.jobs SET image_digest = $1 WHERE id = 'job-contract'",
            &[&NEW],
        )
        .await
        .unwrap();
    let unknown_task = pg::migrate_contract(&mut client, NEW).await.unwrap_err();
    assert!(matches!(
        unknown_task,
        pg::SchemaError::BuildNotRetired {
            relation: "task_instances",
            actual: None,
            ..
        }
    ));

    let legacy_after_refusals: bool = client
        .query_one(
            "SELECT to_regclass('public.jobs_one_active_per_org') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        legacy_after_refusals,
        "no destructive fixup ran before the guard"
    );
    let validated_after_refusals: bool = client
        .query_one(
            "SELECT convalidated FROM pg_constraint WHERE conname = 'orgs_contract_probe'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!validated_after_refusals);

    client
        .execute(
            "UPDATE public.task_instances SET image_digest = $1 WHERE id = 'task-contract'",
            &[&NEW],
        )
        .await
        .unwrap();
    client
        .batch_execute(
            "ALTER TABLE public.config_versions ADD CONSTRAINT config_versions_org_version_legacy \
             UNIQUE (org_id, version); \
             INSERT INTO public.schema_migrations \
                (id, catalog_hash, kind, relation, statement, applied_by) \
             VALUES ('history-0013-expand', \
                     'e25bfd292b19ea03d2c44d74853fc2861bd7aa4b50b9c29ca9688c07603046c0', \
                     'applied', 'pair_labels', 'SELECT 1', 'schema contract test')",
        )
        .await
        .unwrap();
    let missing_history = pg::migrate_contract(&mut client, NEW).await.unwrap_err();
    assert!(matches!(
        missing_history,
        pg::SchemaError::ContractNotReady { fixup, .. }
            if fixup == "0015_dataset_id_org_unique_contract"
    ));
    client
        .batch_execute(
            "ALTER TABLE public.config_versions \
             DROP CONSTRAINT config_versions_org_version_legacy",
        )
        .await
        .unwrap();
    pg::migrate_contract(&mut client, NEW)
        .await
        .expect("an already-absent org unique needs no historical expand hash");
    let legacy_after_contract: bool = client
        .query_one(
            "SELECT to_regclass('public.jobs_one_active_per_org') IS NOT NULL",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !legacy_after_contract,
        "the post-retire contract dropped the old index"
    );
    let validated: bool = client
        .query_one(
            "SELECT convalidated FROM pg_constraint WHERE conname = 'orgs_contract_probe'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(validated, "the contract validates deferred constraints");

    let contract_rows: i64 = client
        .query_one(
            "SELECT count(*) FROM public.fixups \
             WHERE name IN ('0003_per_dataset_locks', '0013_drop_org_scoped_unique_keys', \
                            '0015_dataset_id_org_unique_contract')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(contract_rows, 3);
    pg::migrate_contract(&mut client, NEW).await.unwrap();
    let after_second_run: i64 = client
        .query_one(
            "SELECT count(*) FROM public.fixups \
             WHERE name IN ('0003_per_dataset_locks', '0013_drop_org_scoped_unique_keys', \
                            '0015_dataset_id_org_unique_contract')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        after_second_run, contract_rows,
        "contract work is semantics-once"
    );

    client
        .execute(
            "UPDATE public.jobs SET state = 'succeeded', image_digest = $1 WHERE id = 'job-contract'",
            &[&OLD],
        )
        .await
        .unwrap();
    client
        .execute(
            "UPDATE public.task_instances SET state = 'succeeded', image_digest = $1 \
             WHERE id = 'task-contract'",
            &[&OLD],
        )
        .await
        .unwrap();
    client
        .batch_execute(
            "INSERT INTO public.jobs \
                (id, org_id, kind, state, image_digest) \
             VALUES ('job-queued-contract', 'org-contract', 'org_purge', 'queued', NULL)",
        )
        .await
        .unwrap();
    pg::migrate_contract(&mut client, NEW)
        .await
        .expect("a never-started row with no live task is not an executing old worker");
}
