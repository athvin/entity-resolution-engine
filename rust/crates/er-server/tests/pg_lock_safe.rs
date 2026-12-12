//! Verify-only boots, online index creation, and bounded lock waits against a
//! real Postgres. ONE test with sequential phases (the pg_* file-level rule).

use er_server::pg;

use crate::common;

#[tokio::test]
async fn current_boots_verify_only_indexes_go_online_and_locks_retry() {
    let Some(db) = common::fresh_db("lock_safe").await else {
        return;
    };
    let dsn = db.dsn().to_string();
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    pg::ensure_event_triggers(&mut client).await.unwrap();

    // A current or ahead boot must not replace the newer function, drop a
    // newer column, or issue any DDL.
    client
        .batch_execute(
            "CREATE OR REPLACE FUNCTION public.er_history() RETURNS trigger \
             LANGUAGE plpgsql AS $fn$ BEGIN RAISE EXCEPTION 'newer-history-body'; END $fn$; \
             ALTER TABLE public.jobs ADD COLUMN future_release_column text;",
        )
        .await
        .unwrap();
    client
        .batch_execute("DELETE FROM public.ddl_log")
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let definition: String = client
        .query_one(
            "SELECT pg_get_functiondef('public.er_history()'::regprocedure)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(definition.contains("newer-history-body"), "{definition}");
    let logged: i64 = client
        .query_one("SELECT count(*) FROM public.ddl_log", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(logged, 0, "a current boot issued no DDL");
    let ahead_column: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'jobs' \
               AND column_name = 'future_release_column'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(ahead_column, 1, "an ahead column survived the old boot");

    // An existing relation's index is built concurrently and restored.
    client
        .batch_execute("DROP INDEX public.jobs_one_active_per_dataset")
        .await
        .unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let statement: String = client
        .query_one(
            "SELECT command_text FROM public.ddl_log \
             WHERE command_text LIKE '%jobs_one_active_per_dataset%' ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        statement.contains("CONCURRENTLY"),
        "the existing-store index was not built concurrently: {statement}"
    );

    // A held table lock times out and is retried until the holder releases.
    client
        .batch_execute("ALTER TABLE public.jobs DROP COLUMN finished_at")
        .await
        .unwrap();
    let (mut holder, connection) = tokio_postgres::connect(&dsn, tokio_postgres::NoTls)
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let held = tokio::spawn(async move {
        let tx = holder.transaction().await.unwrap();
        tx.batch_execute("LOCK TABLE public.jobs IN ACCESS EXCLUSIVE MODE")
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        tx.commit().await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let started = std::time::Instant::now();
    pg::ensure_schema_with_lock_timeout(&mut client, "50ms")
        .await
        .unwrap();
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(100),
        "the lock wait did not time out before retrying"
    );
    held.await.unwrap();
    let restored: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'jobs' AND column_name = 'finished_at'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(restored, 1, "the lock-safe migration completed");
}
