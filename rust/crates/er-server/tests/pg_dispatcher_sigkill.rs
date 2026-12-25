//! Real SIGKILL windows for #1583. The parent starts this test binary as a
//! child, waits for the child to commit the named state, then kills it.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use er_server::{dispatcher, pg};

use crate::common;
use crate::executor_harness;

const SCENARIO: &str = "ER_DISPATCHER_CRASH_SCENARIO";
const MARKER: &str = "ER_DISPATCHER_CRASH_MARKER";
const DSN: &str = "ER_DISPATCHER_CRASH_DSN";
const REPORT_JOB: &str = "ER_DISPATCHER_CRASH_REPORT_JOB";

fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
        .unwrap()
        .and_utc()
}

async fn notify(client: &mut tokio_postgres::Client, commit: bool) {
    let tx = client.transaction().await.unwrap();
    let job_id = std::env::var(REPORT_JOB).unwrap();
    let settled = er_entities::job::update::settle(&tx, "succeeded", None, None, &job_id)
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
    if commit {
        tx.commit().await.unwrap();
    }
}

#[test]
fn crash_child() {
    let Ok(scenario) = std::env::var(SCENARIO) else {
        return;
    };
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let dsn = std::env::var(DSN).unwrap();
        let mut client = pg::connect(&dsn).await.unwrap();
        match scenario.as_str() {
            "dispatching" => {
                pg::claim(&client, 1).await.unwrap();
            }
            "control" => {
                er_entities::task_instance::update::claim_control(
                    &client,
                    "dead-epoch",
                    er_server::result_delivery::PUSH_TASK,
                )
                .await
                .unwrap();
            }
            "notify-uncommitted" => notify(&mut client, false).await,
            "notify-committed" => notify(&mut client, true).await,
            "downtime" => {}
            other => panic!("unknown crash scenario {other}"),
        }
        std::fs::write(std::env::var(MARKER).unwrap(), b"ready").unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    });
}

fn spawn(root: &Path, dsn: &str, scenario: &str, report_job: Option<&str>) -> Child {
    let marker = root.join(scenario);
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "pg_dispatcher_sigkill::crash_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(SCENARIO, scenario)
        .env(MARKER, marker)
        .env(DSN, dsn)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(job_id) = report_job {
        command.env(REPORT_JOB, job_id);
    }
    command.spawn().unwrap()
}

async fn kill_after_marker(root: &Path, mut child: Child, scenario: &str) {
    let marker = root.join(scenario);
    for _ in 0..600 {
        if marker.exists() {
            child.kill().unwrap();
            let status = child.wait().unwrap();
            assert!(!status.success(), "the child must die at the marked window");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("{scenario} did not reach its crash window")
}

async fn org_id(client: &tokio_postgres::Client) -> String {
    pg::org_id_by_name(client, "acme").await.unwrap().unwrap()
}

#[tokio::test]
async fn sigkill_recovers_jobs_notifications_and_schedules() {
    let Some(db) = common::fresh_db("dispatcher_sigkill").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/tmp/acme.yaml")
        .await
        .unwrap();
    pg::converge_default_datasets(&mut client).await.unwrap();
    let org = org_id(&client).await;
    let root = std::env::temp_dir().join(format!("er_sigkill_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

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
    kill_after_marker(
        &root,
        spawn(&root, &dsn, "dispatching", None),
        "dispatching",
    )
    .await;
    er_entities::job::update::adopt(&client, "recovery")
        .await
        .unwrap();
    assert_eq!(
        pg::get_job(&client, &org, &job.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "queued"
    );
    let mut harness = executor_harness::Harness::start(&dsn, root.clone()).await;
    assert!(
        dispatcher::dispatch_once(&client, Some(&mut harness.executor))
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
        dispatcher::dispatch_once(&client, Some(&mut harness.executor))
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
    kill_after_marker(&root, spawn(&root, &dsn, "control", None), "control").await;
    er_entities::task_instance::update::adopt(&client, "recovery")
        .await
        .unwrap();
    let control = er_entities::task_instance::update::claim_control(
        &client,
        "new-epoch",
        er_server::result_delivery::PUSH_TASK,
    )
    .await
    .unwrap()
    .into_iter()
    .next()
    .unwrap();
    assert_eq!(control.job_id, control_job.id);
    er_entities::job::update::settle(&client, "succeeded", None, None, &control_job.id)
        .await
        .unwrap();
    drop(harness);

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
    let claimed = pg::claim(&client, 1).await.unwrap().unwrap();
    er_server::taskpg::plan(
        &mut client,
        &claimed,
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

    kill_after_marker(
        &root,
        spawn(&root, &dsn, "notify-uncommitted", Some(&report_job.id)),
        "notify-uncommitted",
    )
    .await;
    let counts = client
        .query_one(
            "SELECT (SELECT count(*) FROM webhook_deliveries), (SELECT count(*) FROM mail_deliveries)",
            &[],
        )
        .await
        .unwrap();
    assert_eq!((counts.get::<_, i64>(0), counts.get::<_, i64>(1)), (0, 0));

    kill_after_marker(
        &root,
        spawn(&root, &dsn, "notify-committed", Some(&report_job.id)),
        "notify-committed",
    )
    .await;
    assert_eq!(
        er_server::mail::drain(&client, &er_server::mail::Mailer::logging(), 8)
            .await
            .unwrap(),
        1
    );
    let counts = client
        .query_one(
            "SELECT (SELECT count(*) FROM webhook_deliveries), (SELECT count(*) FROM mail_deliveries WHERE state = 'sent')",
            &[],
        )
        .await
        .unwrap();
    assert_eq!((counts.get::<_, i64>(0), counts.get::<_, i64>(1)), (1, 1));

    let dataset = common::default_dataset(&client, "acme").await;
    client
        .execute(
            "INSERT INTO schedules (id, org_id, dataset_id, kind, cron, last_enqueued_at) VALUES ('weekly', $1, $2, 'train', '0 3 * * 0', '2026-10-18 03:00:00')",
            &[&org, &dataset],
        )
        .await
        .unwrap();
    kill_after_marker(&root, spawn(&root, &dsn, "downtime", None), "downtime").await;
    assert_eq!(
        dispatcher::schedule_tick(&client, at("2026-10-25 03:00:00"))
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        dispatcher::schedule_tick(&client, at("2026-10-25 03:00:00"))
            .await
            .unwrap(),
        0
    );

    let _ = std::fs::remove_dir_all(root);
}
