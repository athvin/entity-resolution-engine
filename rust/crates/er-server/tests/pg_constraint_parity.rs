//! #914: a store the reconciler healed enforces exactly what a fresh one does.
//!
//! Before this, a column added to an existing store by `ADD COLUMN` never got
//! the CHECK or REFERENCES the fresh DDL gives it inline, so dev, prod and a
//! freshly provisioned store enforced different rules (`tags.kind`,
//! `tags.apply_min_role`, and every `accepted_values` or FK column added after a
//! store's birth). Now the reconciler's ADD carries them, and boot preflight
//! sends a store with any missing constraint through the baseline repair.
//!
//! The proof: snapshot every CHECK and FK constraint of a fresh store, drop
//! them all (a store healed before the fix), boot again, and compare.
//!
//! Gated on `ER_TEST_PG_DSN`; one `#[tokio::test]`.

use er_server::pg;

use crate::common;

/// Every entity-table CHECK / FK constraint: (table, name, kind, definition).
/// History companions are excluded: their `op` CHECK is literal companion DDL,
/// not an entity column, and the parity rule is about entity columns.
async fn constraints(client: &tokio_postgres::Client) -> Vec<(String, String, String, String)> {
    client
        .query(
            "SELECT c.conrelid::regclass::text, c.conname, c.contype::text, pg_get_constraintdef(c.oid) \
             FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
             WHERE c.connamespace = 'public'::regnamespace AND c.contype IN ('c', 'f') \
               AND t.relname NOT LIKE '%\\_history' \
             ORDER BY 1, 2",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| {
            let definition: String = r.get(3);
            (
                r.get(0),
                r.get(1),
                r.get(2),
                definition
                    .strip_suffix(" NOT VALID")
                    .unwrap_or(&definition)
                    .to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_healed_store_carries_the_fresh_stores_check_and_fk_constraints() {
    let Some(db) = common::fresh_db("constraint_parity").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    let fresh = constraints(&client).await;
    assert!(
        fresh.iter().filter(|c| c.2 == "c").count() > 20 && fresh.iter().any(|c| c.2 == "f"),
        "a fresh store carries the generated CHECKs and FKs: {fresh:?}"
    );
    assert!(
        fresh
            .iter()
            .any(|c| c.0 == "tags" && c.1 == "tags_kind_check"),
        "the ticket's own example is in the fresh store: {fresh:?}"
    );

    // A store healed before #914: every one of those constraints missing.
    for (table, name, _, _) in &fresh {
        client
            .batch_execute(&format!(
                "ALTER TABLE public.{table} DROP CONSTRAINT IF EXISTS {name}"
            ))
            .await
            .unwrap();
    }
    assert!(constraints(&client).await.is_empty(), "all dropped");

    pg::ensure_schema(&mut client).await.unwrap();
    let healed = constraints(&client).await;
    assert_eq!(
        healed, fresh,
        "a boot restores the fresh store's CHECK and FK enforcement definitions"
    );
    let unvalidated: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
             WHERE c.connamespace = 'public'::regnamespace AND c.contype IN ('c', 'f') \
               AND t.relname NOT LIKE '%\\_history' AND NOT c.convalidated",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        unvalidated,
        healed.len() as i64,
        "every restored constraint stays NOT VALID until the contract phase"
    );

    // And a historical row that violates a constraint does not fail the boot:
    // the constraint comes back NOT VALID, enforcing new writes only.
    client
        .batch_execute(
            "ALTER TABLE public.tags DROP CONSTRAINT tags_kind_check; \
             INSERT INTO public.orgs (id, name, config_path) VALUES ('o-914', 'o914', '/dev/null'); \
             INSERT INTO public.tags (id, org_id, name, created_by, kind) \
             VALUES ('t-914', 'o-914', 'legacy', 'test', 'bogus')",
        )
        .await
        .unwrap();
    pg::ensure_schema(&mut client)
        .await
        .expect("a violating historical row must not fail the boot");
    let validated: bool = client
        .query_one(
            "SELECT convalidated FROM pg_constraint \
             WHERE conrelid = 'public.tags'::regclass AND conname = 'tags_kind_check'",
            &[],
        )
        .await
        .expect("tags_kind_check is back")
        .get(0);
    assert!(
        !validated,
        "it is NOT VALID: the violating row is tolerated"
    );
    let refused = client
        .execute(
            "INSERT INTO public.tags (id, org_id, name, created_by, kind) \
             VALUES ('t-914b', 'o-914', 'new', 'test', 'bogus')",
            &[],
        )
        .await;
    assert!(refused.is_err(), "but a new violating write is refused");
}
