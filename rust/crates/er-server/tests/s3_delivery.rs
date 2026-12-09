//! Result delivery's S3 transport (#1607) against a real S3-compatible store,
//! behind `ER_TEST_S3_ENDPOINT` + `ER_TEST_S3_KEY_ID` + `ER_TEST_S3_SECRET`
//! (`ER_TEST_S3_BUCKET` names the bucket, default `er-lake-e2e`) — the same
//! stand-in, and the same variables, as er-cli's `s3_lake.rs`.
//!
//! What this pins is the protocol on a real wire, which the in-memory store in
//! `src/result_delivery.rs` cannot: that S3's own metadata, copy and
//! conditional headers behave the way the protocol relies on.
//!
//!   * a first delivery leaves exactly the object and its manifest — the
//!     staged `.part-<id>` copy is gone — with the delivery id, checksum and
//!     row count stamped on the object and the manifest agreeing with the
//!     bytes;
//!   * a retry finds its own object and finishes without writing it again,
//!     including one that crashed between the copy and the cleanup;
//!   * another delivery's object at the key, or one nobody stamped, is a
//!     `conflict`, and its bytes are untouched;
//!   * the wrong credentials are `access`;
//!   * an artifact larger than one part streams as a multipart upload, a part
//!     at a time, and lands whole and stamped (#1848).
//!
//! What it does NOT pin is the role assumption itself: the stand-in has no
//! STS. The connector's real assumption is proven against a second account on
//! dev (#1848's acceptance).
//!
//! Locally:
//! ```sh
//! docker run -d --name er-rustfs -p 9000:9000 \
//!   -e RUSTFS_ACCESS_KEY=minio -e RUSTFS_SECRET_KEY=minio123 rustfs/rustfs:1.0.4
//! export ER_TEST_S3_ENDPOINT=localhost:9000 ER_TEST_S3_KEY_ID=minio ER_TEST_S3_SECRET=minio123
//! cargo test -p er-server --test main s3_delivery
//! ```

use er_server::result_delivery::{
    DeliveryPlan, Failure, FailureClass, ItemState, Manifest, PART_BYTES, PlannedItem,
    S3Destination, S3Transport, Source, Staging, Stamp, Trigger, deliver, manifest_key, part_key,
};
use sha2::Digest as _;

struct StandIn {
    endpoint: String,
    key_id: String,
    secret: String,
    bucket: String,
}

fn stand_in() -> Option<StandIn> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    Some(StandIn {
        endpoint: var("ER_TEST_S3_ENDPOINT")?,
        key_id: var("ER_TEST_S3_KEY_ID")?,
        secret: var("ER_TEST_S3_SECRET")?,
        bucket: var("ER_TEST_S3_BUCKET").unwrap_or_else(|| "er-lake-e2e".to_string()),
    })
}

fn client(s3: &StandIn, secret: &str) -> aws_sdk_s3::Client {
    let endpoint = if s3.endpoint.starts_with("http") {
        s3.endpoint.clone()
    } else {
        format!("http://{}", s3.endpoint)
    };
    let http = aws_smithy_http_client::Builder::new()
        .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
            aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
        ))
        .build_https();
    let config = aws_sdk_s3::config::Builder::new()
        .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
        .region(aws_sdk_s3::config::Region::new("us-east-1"))
        .endpoint_url(endpoint)
        .force_path_style(true)
        .http_client(http)
        .credentials_provider(aws_sdk_s3::config::Credentials::new(
            &s3.key_id, secret, None, None, "stand-in",
        ))
        .build();
    aws_sdk_s3::Client::from_conf(config)
}

fn plan(bucket: &str, prefix: &str) -> DeliveryPlan {
    let key = |kind: &str| format!("{prefix}contacts/run-1/{kind}.jsonl");
    DeliveryPlan {
        binding_id: "b1".into(),
        connection_id: "c1".into(),
        dataset: "contacts".into(),
        run_id: "run-1".into(),
        snapshot: 12,
        config_version: Some(4),
        format: "jsonl".into(),
        trigger: Trigger::AfterRun,
        destination: S3Destination {
            bucket: bucket.into(),
            prefix: prefix.into(),
            region: "us-east-1".into(),
            role_arn: "arn:aws:iam::123456789012:role/er-delivery".into(),
            external_id: "er-test".into(),
        },
        items: vec![
            PlannedItem {
                delivery_id: er_ids::new_v7(),
                kind: "golden".into(),
                key: key("golden"),
                // The opener below stands in for the staged artifact.
                staging: Staging::File {
                    path: "/staged/golden.jsonl".into(),
                },
            },
            PlannedItem {
                delivery_id: er_ids::new_v7(),
                kind: "lineage".into(),
                key: key("lineage"),
                staging: Staging::File {
                    path: "/staged/lineage.jsonl".into(),
                },
            },
        ],
    }
}

/// What the pod would have measured, staging `body` for `item`.
fn staged(item: &PlannedItem, body: &[u8]) -> Stamp {
    Stamp {
        delivery_id: item.delivery_id.clone(),
        sha256: hex::encode(sha2::Sha256::digest(body)),
        rows: i64::try_from(body.split(|b| *b == b'\n').count().saturating_sub(1)).unwrap(),
        bytes: i64::try_from(body.len()).unwrap(),
    }
}

/// The staged artifact, opened as the connector opens it.
fn open(body: &[u8]) -> impl FnOnce() -> std::future::Ready<Result<Source, Failure>> {
    let body = body.to_vec();
    move || std::future::ready(Ok(Box::pin(std::io::Cursor::new(body)) as Source))
}

async fn keys(client: &aws_sdk_s3::Client, bucket: &str, prefix: &str) -> Vec<String> {
    let listed = client
        .list_objects_v2()
        .bucket(bucket)
        .prefix(prefix)
        .send()
        .await
        .unwrap();
    let mut keys: Vec<String> = listed
        .contents()
        .iter()
        .filter_map(|o| o.key().map(str::to_string))
        .collect();
    keys.sort();
    keys
}

async fn body(client: &aws_sdk_s3::Client, bucket: &str, key: &str) -> Vec<u8> {
    client
        .get_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .unwrap()
        .body
        .collect()
        .await
        .unwrap()
        .into_bytes()
        .to_vec()
}

#[tokio::test]
async fn a_delivery_lands_once_and_never_over_another() {
    let Some(s3) = stand_in() else {
        return;
    };
    let client = client(&s3, &s3.secret);
    // Idempotent by the store: an existing bucket answers "already owned".
    let _ = client.create_bucket().bucket(&s3.bucket).send().await;
    let prefix = format!("result-delivery-{}/", er_ids::new_v7());
    let plan = plan(&s3.bucket, &prefix);
    let transport = S3Transport::new(client.clone(), &s3.bucket, "the stand-in's key");
    let golden = &plan.items[0];
    const GOLDEN: &str = "{\"entity_id\":\"e1\"}\n{\"entity_id\":\"e2\"}\n";

    // ---- a first delivery: the object and its manifest, nothing else ----
    let sent = deliver(
        &transport,
        &plan,
        golden,
        &staged(golden, GOLDEN.as_bytes()),
        open(GOLDEN.as_bytes()),
    )
    .await
    .unwrap();
    let ItemState::Sent {
        manifest_key: written_manifest,
        rows,
        bytes,
        sha256,
        already_present,
    } = sent
    else {
        panic!("{sent:?}")
    };
    assert!(!already_present);
    assert_eq!((rows, bytes), (2, i64::try_from(GOLDEN.len()).unwrap()));
    assert_eq!(written_manifest, manifest_key(&golden.key));
    assert_eq!(
        keys(&client, &s3.bucket, &prefix).await,
        vec![golden.key.clone(), manifest_key(&golden.key)],
        "the staged copy is gone"
    );
    assert_eq!(
        body(&client, &s3.bucket, &golden.key).await,
        GOLDEN.as_bytes()
    );
    let head = client
        .head_object()
        .bucket(&s3.bucket)
        .key(&golden.key)
        .send()
        .await
        .unwrap();
    let meta = head.metadata().unwrap();
    assert_eq!(
        meta.get("er-delivery-id"),
        Some(&golden.delivery_id),
        "the copy kept the stamp"
    );
    assert_eq!(meta.get("er-sha256"), Some(&sha256));
    let manifest: Manifest =
        serde_json::from_slice(&body(&client, &s3.bucket, &manifest_key(&golden.key)).await)
            .unwrap();
    assert_eq!(manifest.sha256, sha256);
    assert_eq!(manifest.rows, 2);
    assert_eq!(manifest.run_id, "run-1");
    assert_eq!(manifest.snapshot, 12);
    assert_eq!(manifest.config_version, Some(4));
    assert_eq!(manifest.delivery_id, golden.delivery_id);

    // ---- a retry finishes what it finds, and writes nothing twice ----
    let mut called = false;
    let again = deliver(
        &transport,
        &plan,
        golden,
        &staged(golden, b"changed\n"),
        || {
            called = true;
            open(b"changed\n")()
        },
    )
    .await
    .unwrap();
    assert!(
        !called,
        "a retry that finds its own object never reads the staged artifact again"
    );
    assert!(matches!(
        again,
        ItemState::Sent {
            already_present: true,
            ..
        }
    ));
    assert_eq!(
        body(&client, &s3.bucket, &golden.key).await,
        GOLDEN.as_bytes()
    );

    // ---- a crash between the copy and the cleanup ----
    let lineage = &plan.items[1];
    let staged_key = part_key(&lineage.key, &lineage.delivery_id);
    for key in [&staged_key, &lineage.key] {
        client
            .put_object()
            .bucket(&s3.bucket)
            .key(key)
            .metadata("er-delivery-id", &lineage.delivery_id)
            .metadata("er-sha256", "f00d")
            .metadata("er-rows", "7")
            .body(aws_sdk_s3::primitives::ByteStream::from_static(
                b"earlier\n",
            ))
            .send()
            .await
            .unwrap();
    }
    let finished = deliver(
        &transport,
        &plan,
        lineage,
        &staged(lineage, b"never\n"),
        open(b"never\n"),
    )
    .await
    .unwrap();
    assert!(matches!(
        finished,
        ItemState::Sent { already_present: true, rows: 7, ref sha256, .. } if sha256 == "f00d"
    ));
    assert!(
        !keys(&client, &s3.bucket, &prefix)
            .await
            .contains(&staged_key),
        "the retry removed the staged copy the crash left"
    );
    assert_eq!(body(&client, &s3.bucket, &lineage.key).await, b"earlier\n");

    // ---- another delivery's object, or one nobody stamped, is never replaced ----
    let mut theirs = plan.clone();
    theirs.items[0].delivery_id = er_ids::new_v7();
    let refused = deliver(
        &transport,
        &theirs,
        &theirs.items[0],
        &staged(&theirs.items[0], b"mine\n"),
        open(b"mine\n"),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.class, FailureClass::Conflict, "{refused:?}");
    assert!(refused.detail.contains(&golden.delivery_id), "{refused:?}");
    assert_eq!(
        body(&client, &s3.bucket, &golden.key).await,
        GOLDEN.as_bytes()
    );
    let hand_made = format!("{prefix}hand/made.jsonl");
    client
        .put_object()
        .bucket(&s3.bucket)
        .key(&hand_made)
        .body(aws_sdk_s3::primitives::ByteStream::from_static(
            b"customer's own\n",
        ))
        .send()
        .await
        .unwrap();
    let mut onto = plan.clone();
    onto.items[0].key = hand_made.clone();
    let refused = deliver(
        &transport,
        &onto,
        &onto.items[0],
        &staged(&onto.items[0], b"mine\n"),
        open(b"mine\n"),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.class, FailureClass::Conflict);
    assert!(refused.detail.contains("did not write"), "{refused:?}");
    assert_eq!(
        body(&client, &s3.bucket, &hand_made).await,
        b"customer's own\n"
    );

    // ---- the wrong credentials are the destination refusing this system ----
    let wrong = S3Transport::new(client_with_wrong_secret(&s3), &s3.bucket, "a wrong key");
    let mut fresh = plan.clone();
    fresh.items[0].key = format!("{prefix}refused/golden.jsonl");
    let refused = deliver(
        &wrong,
        &fresh,
        &fresh.items[0],
        &staged(&fresh.items[0], GOLDEN.as_bytes()),
        open(GOLDEN.as_bytes()),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.class, FailureClass::Access, "{refused:?}");
    assert!(refused.detail.contains("a wrong key"), "{refused:?}");

    // ---- a large artifact streams as a multipart upload (#1848) ----
    let mut large = plan.clone();
    large.items[0].delivery_id = er_ids::new_v7();
    large.items[0].key = format!("{prefix}large/golden.jsonl");
    let line = b"{\"entity_id\":\"e-0123456789abcdef\",\"name\":\"a padded record line\"}\n";
    let big: Vec<u8> = line
        .iter()
        .copied()
        .cycle()
        .take((PART_BYTES * 2 + PART_BYTES / 3) / line.len() * line.len())
        .collect();
    let sent = deliver(
        &transport,
        &large,
        &large.items[0],
        &staged(&large.items[0], &big),
        open(&big),
    )
    .await
    .unwrap();
    assert!(
        matches!(sent, ItemState::Sent { already_present: false, bytes, .. } if bytes == i64::try_from(big.len()).unwrap()),
        "{sent:?}"
    );
    assert_eq!(body(&client, &s3.bucket, &large.items[0].key).await, big);
    let head = client
        .head_object()
        .bucket(&s3.bucket)
        .key(&large.items[0].key)
        .send()
        .await
        .unwrap();
    assert_eq!(
        head.metadata().unwrap().get("er-delivery-id"),
        Some(&large.items[0].delivery_id),
        "the multipart upload's stamp survives the copy into place"
    );

    // Leave the shared bucket as it was.
    for key in keys(&client, &s3.bucket, &prefix).await {
        let _ = client
            .delete_object()
            .bucket(&s3.bucket)
            .key(key)
            .send()
            .await;
    }
}

fn client_with_wrong_secret(s3: &StandIn) -> aws_sdk_s3::Client {
    client(s3, "not-the-secret")
}
