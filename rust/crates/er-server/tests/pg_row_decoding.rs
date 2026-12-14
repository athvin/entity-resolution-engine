//! Generated control-entity decoders reject row drift without panicking.
//! Gated on `ER_TEST_PG_DSN`; one `#[tokio::test]`.

use er_entities::job::Job;
use er_server::pg;

use crate::common;

#[tokio::test]
async fn generated_control_entity_decoders_reject_missing_and_incompatible_columns() {
    let Some(db) = common::fresh_db("row_decoding").await else {
        return;
    };
    let client = pg::connect(db.dsn()).await.unwrap();

    let missing = client
        .query_one("SELECT 'job'::text AS not_id", &[])
        .await
        .unwrap();
    let error = Job::from_postgres_row(&missing).unwrap_err();
    assert!(error.to_string().contains("id"), "{error:?}");

    let projection = Job::columns()
        .iter()
        .map(|name| {
            if *name == "id" {
                "1::bigint AS id".to_string()
            } else {
                format!("NULL AS {name}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let incompatible = client
        .query_one(&format!("SELECT {projection}"), &[])
        .await
        .unwrap();
    let error = Job::from_postgres_row(&incompatible).unwrap_err();
    assert!(error.to_string().contains("column 0"), "{error:?}");
}
