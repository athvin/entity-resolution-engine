//! Durable contact submission state transitions against Postgres.

use er_entities::contact_submission::{create, read, update};
use er_server::pg;

use crate::common;

#[tokio::test]
async fn receipt_is_unique_and_late_delivery_cannot_settle_a_newer_attempt() {
    let Some(db) = common::fresh_db("contact_submissions").await else {
        return;
    };
    let mut first = pg::connect(db.dsn()).await.expect("first connection");
    pg::ensure_schema(&mut first).await.expect("schema");
    let second = pg::connect(db.dsn()).await.expect("second connection");
    let id = "06989b26-da18-45a0-a941-da0baf822c4d";

    let (one, two) = tokio::join!(
        create::accept(
            &first,
            id,
            "support",
            "Sam",
            "sam@example.com",
            "API question"
        ),
        create::accept(
            &second,
            id,
            "support",
            "Sam",
            "sam@example.com",
            "API question"
        ),
    );
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 1);
    let (one, two) = tokio::join!(update::claim(&first), update::claim(&second));
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 1);

    let rows = update::settle(&first, id, 1, "submitted", "")
        .await
        .unwrap();
    assert_eq!(rows[0].state, "submitted");
    let rows = update::provider_event(&second, id, 1, "failed", "ses_bounce")
        .await
        .unwrap();
    assert_eq!(rows[0].state, "failed");
    assert_eq!(
        read::needs_attention(&first).await.unwrap()[0].total,
        Some(1)
    );
    let rows = update::recover(&first, id, "pending").await.unwrap();
    assert_eq!(rows[0].state, "pending");
    let rows = update::claim(&second).await.unwrap();
    assert_eq!(rows[0].attempt, 2);
    assert!(
        update::provider_event(&first, id, 1, "delivered", "")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        update::provider_event(&first, id, 2, "delivered", "")
            .await
            .unwrap()[0]
            .state,
        "delivered"
    );
    assert!(
        update::settle(&first, id, 2, "submitted", "")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        read::needs_attention(&first).await.unwrap()[0].total,
        Some(0)
    );
}
