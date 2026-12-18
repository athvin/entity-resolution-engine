//! Postgres crash-window coverage for the dispatcher (#1583). Each phase leaves
//! the committed state a SIGKILL would leave, then starts a fresh executor.

use er_server::{dispatcher, pg};

use crate::common;
use crate::executor_harness;

async fn org_id(client: &tokio_postgres::Client) -> String {
    pg::org_id_by_name(client, "acme").await.unwrap().unwrap()
}

#[tokio::test]
async fn a_new_dispatcher_recovers_claims_control_tasks_and_notifications() {
    let Some(db) = common::fresh_db("dispatcher_recovery").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/tmp/acme.yaml")
        .await
        .unwrap();
    let org = org_id(&client).await;
    let root = std::env::temp_dir().join(format!("er_recovery_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let first = executor_harness::Harness::start(&dsn, root.clone()).await;
    let job = pg::enqueue(
        &client,
        &org,
        None,
        "run_all_full",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        pg::claim(&client, 1).await.unwrap().unwrap().state,
        "dispatching"
    );

    drop(first);
    let mut second = executor_harness::Harness::start(&dsn, root.clone()).await;
    assert_eq!(
        pg::get_job(&client, &org, &job.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "queued",
        "the committed dispatching claim must release its writer slot"
    );
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut second.executor))
            .await
            .unwrap()
    );
    assert_eq!(
        pg::get_job(&client, &org, &job.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "running"
    );

    er_entities::job::update::settle(&client, "succeeded", None, None, &job.id)
        .await
        .unwrap();
    let control_job = pg::enqueue(
        &client,
        &org,
        None,
        "provision",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut second.executor))
            .await
            .unwrap()
    );
    client
        .execute(
            "UPDATE task_instances SET state = 'scheduled' WHERE job_id = $1 AND kind = 'control'",
            &[&control_job.id],
        )
        .await
        .unwrap();
    let claimed = er_entities::task_instance::update::claim_control(
        &client,
        "dead-epoch",
        er_server::result_delivery::PUSH_TASK,
    )
    .await
    .unwrap()
    .into_iter()
    .next()
    .expect("the provision control task is claimable");
    assert_eq!(claimed.state, "running");

    drop(second);
    let third = executor_harness::Harness::start(&dsn, root.clone()).await;
    let recovered = er_entities::task_instance::read::by_job(&client, &org, &control_job.id)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.id == claimed.id)
        .unwrap();
    assert_eq!(recovered.state, "scheduled");
    assert_eq!(
        er_entities::task_instance::update::claim_control(
            &client,
            "new-epoch",
            er_server::result_delivery::PUSH_TASK,
        )
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap()
        .id,
        claimed.id,
        "the orphaned in-process task runs under the new dispatcher"
    );
    drop(third);
    er_entities::job::update::settle(&client, "succeeded", None, None, &control_job.id)
        .await
        .unwrap();
    let report_job = pg::enqueue(
        &client,
        &org,
        None,
        "train",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    let claimed_report = pg::claim(&client, 1).await.unwrap().unwrap();
    er_server::taskpg::plan(
        &mut client,
        &claimed_report,
        &er_server::dags::dag_for(er_server::dags::JobKind::Train),
        "report-epoch",
        None,
    )
    .await
    .unwrap();

    client
        .execute(
            "UPDATE orgs SET env = jsonb_build_object('ER_RUN_REPORT_TO', 'steward@example.com') WHERE id = $1",
            &[&org],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO webhooks (id, org_id, url, secret, events) VALUES ('hook', $1, 'https://example.test/job', 'secret', '[\"job.succeeded\"]')",
            &[&org],
        )
        .await
        .unwrap();

    // Dropping the transaction models termination after the state transition
    // and notification writes but before commit: neither side may survive.
    {
        let tx = client.transaction().await.unwrap();
        let settled =
            er_entities::job::update::settle(&tx, "succeeded", None, None, &report_job.id)
                .await
                .unwrap()
                .into_iter()
                .next()
                .unwrap();
        er_server::webhook::emit_job_event(&tx, &settled, None)
            .await
            .unwrap();
        er_server::mail::record_run_report(&tx, &settled, &[])
            .await
            .unwrap();
        drop(tx);
    }
    let counts = client
        .query_one(
            "SELECT (SELECT count(*) FROM webhook_deliveries), (SELECT count(*) FROM mail_deliveries)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!((counts.get::<_, i64>(0), counts.get::<_, i64>(1)), (0, 0));

    let tx = client.transaction().await.unwrap();
    let settled = er_entities::job::update::settle(&tx, "succeeded", None, None, &report_job.id)
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    er_server::webhook::emit_job_event(&tx, &settled, None)
        .await
        .unwrap();
    er_server::mail::record_run_report(&tx, &settled, &[])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        er_server::mail::drain(&client, &er_server::mail::Mailer::logging(), 8)
            .await
            .unwrap(),
        1
    );
    let states = client
        .query_one(
            "SELECT (SELECT state FROM webhook_deliveries), (SELECT state FROM mail_deliveries)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        (states.get::<_, String>(0), states.get::<_, String>(1)),
        ("pending".to_string(), "sent".to_string())
    );

    let _ = std::fs::remove_dir_all(root);
}
