//! Concurrent processes ensuring the control-plane schema against a LIVE OLDER
//! store (behind `ER_TEST_PG_DSN`).
//!
//! Transactional DDL takes the `erserver.ensure_schema` transaction-scoped
//! advisory lock. Existing-table indexes use `CREATE INDEX CONCURRENTLY`, which
//! cannot run in a transaction, so that phase holds a separate session-scoped
//! index-build advisory lock and releases it after the builds. Acquisition uses
//! bounded `pg_try_advisory_lock` polling: a blocking advisory wait retains a
//! virtual transaction and can deadlock concurrent index creation through the
//! advisory wait queue. Without index-build serialization, six boots reliably
//! reproduce a three-way deadlock:
//!
//! ```text
//! ERROR: deadlock detected
//! DETAIL: Process A waits for ShareUpdateExclusiveLock on relation R; blocked by B.
//!         Process B waits for ShareLock on virtual transaction V; blocked by C.
//!         Process C waits for ShareUpdateExclusiveLock on relation R; blocked by A.
//! ```
//!
//! Two concurrent boots are not enough to see it reliably: the transactional
//! phases serialize them and they reach index creation at different times.
//! Six boots overlap enough to collide. The real concurrent booters are the
//! `er-migrate` init container, the API, the standalone dispatcher, and a
//! hand-run `er-server migrate`.
//!
//! A fresh database cannot reproduce this: its indexes are created transactionally
//! with their new tables. The store has to be AGED first, which is why this
//! borrows `pg_schema_replay.rs`'s recipe.
//!
//! Run with the DSN of a superuser on an admin database:
//!   ER_TEST_PG_DSN='host=localhost port=5433 user=postgres password=er dbname=postgres' \
//!     cargo test -p er-server --test main pg_schema_race
//!
//! ONE test with sequential phases (the file-level rule `pg_serial.rs` checks).

use er_server::pg;

use crate::common;

/// Each round re-ages the store, because a healed one has nothing deferred and
/// no fixup left to apply — the second round of a naive loop would prove
/// nothing. Rounds beyond the first are margin: the unserialised version failed
/// on round 0 every time.
const ROUNDS: usize = 6;

/// Boots per round. **Two is not enough** — the transactional phases serialize
/// a pair into staying naturally offset, so the index-build collision needs
/// more simultaneous booters than any single deploy creates today.
const BOOTERS: usize = 6;

/// Age the store back to the pre-dataset shape: drop every `dataset_id`, the
/// `datasets` table, and the fixup ledger. The next boot must rebuild columns,
/// constraints, and dependent indexes through the phases this test races.
async fn age(client: &tokio_postgres::Client) -> usize {
    let tables: Vec<String> = client
        .query(
            "SELECT table_name FROM information_schema.columns
             WHERE table_schema = 'public' AND column_name = 'dataset_id'",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    for table in &tables {
        client
            .batch_execute(&format!(
                "ALTER TABLE public.\"{table}\" DROP COLUMN dataset_id CASCADE"
            ))
            .await
            .unwrap();
    }
    client
        .batch_execute("DROP TABLE IF EXISTS public.datasets CASCADE")
        .await
        .unwrap();
    client
        .batch_execute("DELETE FROM public.fixups")
        .await
        .unwrap();
    tables.len()
}

/// One process's boot: its own connection, as a separate pod would have.
async fn boot(dsn: &str) -> Result<(), String> {
    let mut client = pg::connect(dsn).await.map_err(|e| e.to_string())?;
    pg::ensure_schema(&mut client)
        .await
        .map_err(|e| er_server::errfmt::chain(&e))
}

#[tokio::test]
async fn concurrent_boots_against_an_aged_store_do_not_deadlock() {
    let Some(db) = common::fresh_db("schemarace").await else {
        return;
    };
    let dsn = db.dsn().to_string();

    // ---- phase 1: a current store, then age it ----------------------------
    let mut client = pg::connect(&dsn).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let aged = age(&client).await;
    assert!(
        aged >= 10,
        "the catalog should scope well over ten tables by dataset, got {aged}"
    );

    // ---- phase 2: many boots at once, repeatedly --------------------------
    //
    // A deadlock victim is a real boot failure, not a warning: its
    // `ensure_schema` returns Err and `main.rs` turns that into a non-zero
    // exit — so in the cluster it is an init container that fails and a pod
    // that never starts.
    for round in 0..ROUNDS {
        if round > 0 {
            age(&client).await;
        }
        let mut booters = Vec::new();
        for _ in 0..BOOTERS {
            let dsn = dsn.clone();
            booters.push(tokio::spawn(async move { boot(&dsn).await }));
        }
        for (nth, booter) in booters.into_iter().enumerate() {
            let outcome = booter.await.expect("the boot task itself must not panic");
            assert!(
                outcome.is_ok(),
                "round {round}: concurrent boot {nth} failed: {}",
                outcome.unwrap_err()
            );
        }
    }

    // Destructive convergence is the post-retire phase, not any booter's
    // pre-upgrade expand. No active workers exist in this fixture.
    pg::migrate_contract(
        &mut client,
        "sha256:1111111111111111111111111111111111111111111111111111111111111111",
    )
    .await
    .unwrap();

    // ---- phase 3: and the store is actually current afterwards ------------
    //
    // Every boot returning Ok is not enough on its own. Serialising phase 4
    // also has to leave the schema in the state one boot alone would have
    // produced, whichever process got where first — so check the lock swap
    // landed rather than trusting the absence of an error.
    let healed: i64 = client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND column_name = 'dataset_id'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        healed as usize, aged,
        "every aged table regained its dataset_id column"
    );
    let per_dataset: bool = client
        .query_one(
            "SELECT COALESCE((SELECT indisvalid FROM pg_index
             WHERE indexrelid = to_regclass('public.jobs_one_active_per_dataset')), false)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        per_dataset,
        "the per-dataset writer lock must be valid after concurrent boots — a \
         failed or invalid concurrent index build is how the queue silently \
         loses its one-active-job-per-dataset guarantee"
    );
    let legacy: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_indexes
             WHERE schemaname = 'public' AND indexname = 'jobs_one_active_per_org')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !legacy,
        "the superseded org-level lock must be gone — a stale one silently \
         keeps the whole org at one job, which is the limit datasets lifted"
    );
}
