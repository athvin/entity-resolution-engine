//! Job failure recovery over real Postgres (behind `ER_TEST_PG_DSN`).
//!
//! Run with e.g.
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=er password=er dbname=er' \
//!     cargo test -p er-server --test main pg_job_failure

use er_server::pg;

use crate::common;

#[tokio::test]
async fn a_success_clears_a_stale_error() {
    let Some(db) = common::fresh_db("job_retry").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_org(&client, "acme", "/tmp/acme.yaml")
        .await
        .unwrap();
    let org_id: String = client
        .query_one("SELECT id FROM orgs WHERE name = 'acme'", &[])
        .await
        .unwrap()
        .get(0);
    let job = pg::enqueue(
        &client,
        &org_id,
        None,
        "lake_maintain",
        0,
        None,
        None,
        pg::Provenance::default(),
    )
    .await
    .unwrap();

    // A job that fails and then succeeds must not still show the failure:
    // `job-detail.tsx` renders the error panel whenever error_class is present.
    pg::mark(&client, &job.id, "running").await.unwrap();
    let failed = er_entities::job::update::settle(
        &client,
        "failed",
        Some("transient_io"),
        Some("operation timed out"),
        &job.id,
    )
    .await
    .unwrap()
    .into_iter()
    .next()
    .expect("settle returns the failed job");
    assert_eq!(failed.state, "failed");
    assert_eq!(failed.error_class.as_deref(), Some("transient_io"));

    pg::mark(&client, &job.id, "succeeded").await.unwrap();
    let row = client
        .query_one(
            "SELECT state, error_class, error_detail FROM jobs WHERE id = $1",
            &[&job.id],
        )
        .await
        .unwrap();
    let state: String = row.get(0);
    let class: Option<String> = row.get(1);
    let detail: Option<String> = row.get(2);
    assert_eq!(state, "succeeded");
    assert_eq!(
        class, None,
        "a job that finally succeeded must not still report an error"
    );
    assert_eq!(detail, None);
}
