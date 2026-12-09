//! Real PostgreSQL coverage for replacing the Drizzle release hook.

use er_server::{pg, web_migrate};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio_postgres::Client;

use crate::common::fresh_db;

async fn legacy_prefix(client: &mut Client) -> usize {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../frontend/drizzle");
    let journal: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("meta/_journal.json")).unwrap())
            .unwrap();
    let entries = journal["entries"].as_array().unwrap();
    client
        .batch_execute(
            "CREATE SCHEMA drizzle;
             CREATE TABLE drizzle.__drizzle_migrations (
               id serial PRIMARY KEY, hash text NOT NULL, created_at bigint
             )",
        )
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    for entry in entries.iter().take(10) {
        let tag = entry["tag"].as_str().unwrap();
        let time = entry["when"].as_i64().unwrap();
        let sql = std::fs::read_to_string(root.join(format!("{tag}.sql"))).unwrap();
        for statement in sql.split("--> statement-breakpoint") {
            tx.batch_execute(statement).await.unwrap();
        }
        let hash = hex::encode(Sha256::digest(sql));
        tx.execute(
            "INSERT INTO drizzle.__drizzle_migrations (hash, created_at) VALUES ($1, $2)",
            &[&hash, &time],
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    entries.len() - 10
}

async fn schema(client: &Client) -> Vec<String> {
    client
        .query(
            "SELECT concat_ws(' ', table_name, column_name, udt_name, is_nullable, column_default) AS definition
             FROM information_schema.columns WHERE table_schema = 'erweb'
             UNION ALL
             SELECT indexdef FROM pg_indexes WHERE schemaname = 'erweb'
             UNION ALL
             SELECT concat_ws(' ', c.conrelid::regclass, c.conname, pg_get_constraintdef(c.oid))
             FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace
             WHERE n.nspname = 'erweb' ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect()
}

#[tokio::test]
async fn web_history_upgrades_clean_and_legacy_databases_once() {
    let Some(fresh) = fresh_db("web_migrate_fresh").await else {
        return;
    };
    let legacy = fresh_db("web_migrate_legacy").await.unwrap();
    let mut left = pg::connect(fresh.dsn()).await.unwrap();
    let mut right = pg::connect(fresh.dsn()).await.unwrap();
    let (a, b) = tokio::join!(
        web_migrate::migrate(&mut left),
        web_migrate::migrate(&mut right)
    );
    let mut counts = [a.unwrap(), b.unwrap()];
    counts.sort_unstable();

    let mut previous = pg::connect(legacy.dsn()).await.unwrap();
    let missing = legacy_prefix(&mut previous).await;
    assert_eq!(counts, [0, 10 + missing]);
    previous
        .batch_execute(
            "INSERT INTO erweb.users (id, email, display_name, is_super_admin)
             VALUES ('manual', 'admin@example.test', 'Admin', true),
                    ('member', 'member@example.test', 'Member', false)",
        )
        .await
        .unwrap();
    assert_eq!(web_migrate::migrate(&mut previous).await.unwrap(), missing);
    assert_eq!(web_migrate::migrate(&mut previous).await.unwrap(), 0);
    assert_eq!(schema(&left).await, schema(&previous).await);
    let users = previous
        .query(
            "SELECT super_admin_source::text FROM erweb.users ORDER BY id",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(users[0].get::<_, Option<&str>>(0), Some("manual"));
    assert_eq!(users[1].get::<_, Option<&str>>(0), None);

    previous
        .batch_execute(
            "INSERT INTO drizzle.__drizzle_migrations (hash, created_at)
             VALUES ('newer-release', 9999999999999)",
        )
        .await
        .unwrap();
    assert_eq!(web_migrate::migrate(&mut previous).await.unwrap(), 0);
    previous
        .batch_execute("UPDATE drizzle.__drizzle_migrations SET hash = 'drift' WHERE id = 1")
        .await
        .unwrap();
    assert!(matches!(
        web_migrate::migrate(&mut previous).await,
        Err(web_migrate::Error::Diverged { entry: 0 })
    ));
}
