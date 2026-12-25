//! Real-Postgres proof for the operational projections: class aggregation,
//! archived/control exclusion, an empty queue after work drains, and a queue
//! age that counts only jobs the claim could take, from when each became due
//! (#1744).
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::common;
use er_server::pg;

/// The gauge's input: when the oldest claimable job became due. Cap 1, the
/// shipped default, which is what every `pg::claim` below passes too.
async fn oldest_due(client: &tokio_postgres::Client) -> Option<DateTime<Utc>> {
    let rows = er_entities::job::read::operational_oldest_due(client, 1)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "an aggregate without GROUP BY is one row");
    rows[0].oldest_due_at
}

/// Everything the claim would take right now, claimed.
async fn claim_all(client: &tokio_postgres::Client) -> BTreeSet<String> {
    let mut claimed = BTreeSet::new();
    while let Some(job) = pg::claim(client, 1).await.unwrap() {
        claimed.insert(job.id);
    }
    claimed
}

async fn org_with_dataset(client: &tokio_postgres::Client, name: &str) -> (String, String) {
    pg::ensure_org(client, name, "/tmp/config.yaml")
        .await
        .unwrap();
    let org = pg::org_id_by_name(client, name).await.unwrap().unwrap();
    let dataset = pg::default_dataset_id(client, &org).await.unwrap().unwrap();
    (org, dataset)
}

async fn job_created_at(
    client: &tokio_postgres::Client,
    org: &str,
    dataset: &str,
    created: DateTime<Utc>,
) -> String {
    let job = pg::enqueue(
        client,
        org,
        Some(dataset),
        "run_all_full",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();
    client
        .execute(
            "UPDATE jobs SET created_at = $1 WHERE id = $2",
            &[&created, &job.id],
        )
        .await
        .unwrap();
    job.id
}

#[tokio::test]
async fn snapshots_count_live_pod_claims_and_queued_jobs() {
    let Some(db) = common::fresh_db("operational").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let old = chrono::DateTime::from_timestamp(chrono::Utc::now().timestamp() - 1000, 0).unwrap();
    let cases = [
        ("queued", "pod", Some(true)),
        ("running", "pod", Some(true)),
        ("restarting", "pod", Some(true)),
        ("canceling", "pod", Some(true)),
        ("running", "pod", None),
        ("running", "control", Some(true)),
        ("failed", "pod", Some(true)),
    ];
    for (index, (state, kind, live)) in cases.into_iter().enumerate() {
        let name = format!("org-{index}");
        pg::ensure_org(&client, &name, "/tmp/config.yaml")
            .await
            .unwrap();
        let org = pg::org_id_by_name(&client, &name).await.unwrap().unwrap();
        let job = pg::enqueue(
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
        client
            .execute(
                "UPDATE jobs SET resource_class = 'S' WHERE id = $1",
                &[&job.id],
            )
            .await
            .unwrap();
        if index == 0 {
            client.execute("UPDATE jobs SET created_at = $1, not_before = now() + interval '1 day' WHERE id = $2", &[&old, &job.id]).await.unwrap();
        }
        client.execute(
            "INSERT INTO task_instances (id, org_id, job_id, task_id, seq, state, kind, live, resource_class) VALUES ($1, $2, $3, 'train', 0, $4, $5, $6, 'S')",
            &[&format!("task-{index}"), &org, &job.id, &state, &kind, &live],
        ).await.unwrap();
    }
    let queued = er_entities::job::read::operational_queue(&client)
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].resource_class.as_deref(), Some("S"));
    assert_eq!(queued[0].depth, Some(7));
    assert!(
        oldest_due(&client).await.is_some_and(|at| at > old),
        "a job delayed into the future adds nothing to the age, however long ago it was created"
    );
    let active = er_entities::task_instance::read::operational_active(&client)
        .await
        .unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].active, Some(4));
    er_server::ops::snapshot(&client).await.unwrap();
    client
        .execute("UPDATE jobs SET state = 'failed'", &[])
        .await
        .unwrap();
    client
        .execute("UPDATE task_instances SET state = 'failed'", &[])
        .await
        .unwrap();
    assert_eq!(
        er_entities::job::read::operational_queue(&client)
            .await
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        er_entities::task_instance::read::operational_active(&client)
            .await
            .unwrap()
            .len(),
        0
    );
    er_server::ops::snapshot(&client).await.unwrap();
    client
        .execute("ALTER TABLE jobs RENAME TO jobs_unavailable", &[])
        .await
        .unwrap();
    assert!(
        er_server::ops::snapshot(&client).await.is_err(),
        "a failed read cannot publish a healthy empty queue"
    );
    client
        .execute("ALTER TABLE jobs_unavailable RENAME TO jobs", &[])
        .await
        .unwrap();

    // ---- the age agrees with the claim (#1744) ------------------------------
    // Every job below is created at a distinct second, so an age that comes
    // from the wrong job names it. Every earlier job is `failed` by now.
    let now = Utc::now().timestamp();
    let ago = |secs: i64| DateTime::from_timestamp(now - secs, 0).unwrap();
    let fixtures = [
        (ago(1000), "the free job"),
        (ago(2000), "the fenced job"),
        (ago(6000), "the capped job"),
        (ago(7000), "the write-locked job"),
        (ago(8000), "the resumed job's first enqueue"),
        (ago(9000), "the delayed purge"),
    ];
    let which = |at: Option<DateTime<Utc>>| {
        at.map_or("nothing", |at| {
            fixtures
                .iter()
                .find(|(t, _)| *t == at)
                .map_or("an unexpected job", |(_, n)| *n)
        })
    };

    // The two holds by design need a job already active: claimed for real.
    let (lock_org, lock_ds) = org_with_dataset(&client, "wait_locked").await;
    client
        .execute(
            "UPDATE public.orgs SET max_concurrent_jobs = 5 WHERE id = $1",
            &[&lock_org],
        )
        .await
        .unwrap();
    let lock_writer = job_created_at(&client, &lock_org, &lock_ds, ago(10)).await;
    let (cap_org, cap_ds) = org_with_dataset(&client, "wait_capped").await;
    let cap_writer = job_created_at(&client, &cap_org, &cap_ds, ago(10)).await;
    assert_eq!(
        claim_all(&client).await,
        BTreeSet::from([lock_writer.clone(), cap_writer.clone()])
    );

    // Due and held by nothing, a dataset delete's purge enqueued as the DELETE
    // handler does it, and a job resumed through the real statement.
    let (free_org, free_ds) = org_with_dataset(&client, "wait_free").await;
    let free = job_created_at(&client, &free_org, &free_ds, ago(1000)).await;
    let (del_org, del_ds) = org_with_dataset(&client, "wait_deleted").await;
    let purge = pg::enqueue_deferred(
        &client,
        &del_org,
        Some(&del_ds),
        "dataset_purge",
        Some(&format!("purge:dataset:{del_ds}")),
        None,
        er_server::purge::DEFAULT_GRACE_HOURS * 3600,
        pg::Provenance::default(),
    )
    .await
    .unwrap()
    .id;
    client
        .execute(
            "UPDATE jobs SET created_at = $1 WHERE id = $2",
            &[&ago(9000), &purge],
        )
        .await
        .unwrap();
    let (res_org, res_ds) = org_with_dataset(&client, "wait_resumed").await;
    let resumed = job_created_at(&client, &res_org, &res_ds, ago(8000)).await;
    client
        .execute(
            "UPDATE jobs SET state = 'failed' WHERE id = $1",
            &[&resumed],
        )
        .await
        .unwrap();
    let replacement = pg::resume_job(&client, &res_org, &resumed)
        .await
        .unwrap()
        .unwrap();
    let got = oldest_due(&client).await;
    assert_eq!(
        got,
        Some(ago(1000)),
        "a delayed purge and a just-resumed job add nothing; the age came from {}",
        which(got)
    );

    // Behind its dataset's writer, behind its org's cap, and behind only an
    // unreleased remote attempt left by an earlier job on its dataset.
    let locked = job_created_at(&client, &lock_org, &lock_ds, ago(7000)).await;
    pg::create_dataset_byo(
        &client,
        &cap_org,
        "second",
        None,
        "person",
        "/tmp/second.yaml",
        &serde_json::json!({ "ER_CONFIG_PATH": "/tmp/second.yaml" }),
        None,
        None,
        None,
    )
    .await
    .unwrap();
    let cap_ds2 = pg::get_dataset(&client, &cap_org, "second")
        .await
        .unwrap()
        .unwrap()
        .id;
    let capped = job_created_at(&client, &cap_org, &cap_ds2, ago(6000)).await;
    let (fence_org, fence_ds) = org_with_dataset(&client, "wait_fenced").await;
    let earlier = job_created_at(&client, &fence_org, &fence_ds, ago(3000)).await;
    client
        .execute(
            "UPDATE jobs SET state = 'failed' WHERE id = $1",
            &[&earlier],
        )
        .await
        .unwrap();
    client.execute(
        "INSERT INTO task_instances (id, org_id, job_id, task_id, seq, state, kind, live, resource_class) VALUES ('task-fenced', $1, $2, 'run', 0, 'failed', 'pod', false, 'S')",
        &[&fence_org, &earlier],
    ).await.unwrap();
    client.execute(
        "INSERT INTO remote_attempts (id, org_id, dataset_id, job_id, task_instance_id, launch, binding_generation, namespace, phase) VALUES ('attempt-fenced', $1, $2, $3, 'task-fenced', 1, 1, 'synthetic', 'unknown')",
        &[&fence_org, &fence_ds, &earlier],
    ).await.unwrap();
    let fenced = job_created_at(&client, &fence_org, &fence_ds, ago(2000)).await;
    let got = oldest_due(&client).await;
    assert_eq!(
        got,
        Some(ago(2000)),
        "the writer lock and the org cap hold a job by design and add nothing; a fence that \
         outlives its job is reconciliation stuck and counts. The age came from {}",
        which(got)
    );

    // The control: the claim takes exactly the due, unheld jobs, so every
    // hold above was real, and the fence is the one hold the age ignores.
    assert_eq!(
        claim_all(&client).await,
        BTreeSet::from([free.clone(), replacement])
    );
    client
        .execute(
            "UPDATE remote_attempts SET released_at = now(), phase = 'committed'",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(claim_all(&client).await, BTreeSet::from([fenced]));
    let got = oldest_due(&client).await;
    assert_eq!(
        got,
        None,
        "only held and delayed jobs remain, so the gauge reads zero; it came from {}",
        which(got)
    );

    // Each hold was the reason: lift one and its job counts at once, which
    // is the one-snapshot spike the alarm's three minutes absorb.
    for (writer, held, at) in [(&cap_writer, &capped, 6000), (&lock_writer, &locked, 7000)] {
        client
            .execute(
                "UPDATE jobs SET state = 'succeeded', finished_at = now() WHERE id = $1",
                &[writer],
            )
            .await
            .unwrap();
        let got = oldest_due(&client).await;
        assert_eq!(got, Some(ago(at)), "the age came from {}", which(got));
        assert_eq!(claim_all(&client).await, BTreeSet::from([held.clone()]));
    }
    assert_eq!(oldest_due(&client).await, None);
}
