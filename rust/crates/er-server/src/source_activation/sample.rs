//! Receive both parts before holding a publication lock. A dropped request
//! removes its private staging file. Only a committed receipt names a consumer.

use std::path::Path;

use axum::extract::Multipart;
use axum::http::StatusCode;
use axum::response::Response;
use sha2::{Digest, Sha256};
use tempfile::TempPath;
use tokio::io::AsyncWriteExt;

use super::super::{SourceDraftIn, detail_err};

pub(super) const REVIEW_LIMIT: usize = 65536;

pub(super) struct Sample {
    pub review: SourceDraftIn,
    pub path: TempPath,
    pub sha256: String,
}

fn malformed(error: axum::extract::multipart::MultipartError) -> Box<Response> {
    let status = if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        StatusCode::PAYLOAD_TOO_LARGE
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    Box::new(detail_err(status, "invalid or incomplete multipart upload"))
}

fn staging_error(error: std::io::Error) -> Box<Response> {
    tracing::warn!(kind = ?error.kind(), "cannot stage the source activation");
    Box::new(detail_err(
        StatusCode::SERVICE_UNAVAILABLE,
        "cannot stage the sample",
    ))
}

pub(super) async fn receive(
    mut parts: Multipart,
    root: &Path,
    max_bytes: usize,
) -> Result<Sample, Box<Response>> {
    let mut review = None;
    let mut sample = None;
    while let Some(mut field) = parts.next_field().await.map_err(malformed)? {
        match field.name() {
            Some("review") if review.is_none() => {
                let mut json = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(malformed)? {
                    if chunk.len() > REVIEW_LIMIT - json.len() {
                        return Err(Box::new(detail_err(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "source review is too large",
                        )));
                    }
                    json.extend_from_slice(&chunk);
                }
                review = Some(serde_json::from_slice(&json).map_err(|_| {
                    Box::new(detail_err(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "review must contain a source draft",
                    ))
                })?);
            }
            Some("file") if sample.is_none() => {
                let (file, path) = tempfile::Builder::new()
                    .prefix(".activation-")
                    .tempfile_in(root)
                    .map_err(staging_error)?
                    .into_parts();
                let mut file = tokio::fs::File::from_std(file);
                let mut digest = Sha256::new();
                let mut count = 0;
                while let Some(chunk) = field.chunk().await.map_err(malformed)? {
                    if chunk.len() > max_bytes - count {
                        return Err(Box::new(detail_err(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "sample exceeds the import size limit",
                        )));
                    }
                    count += chunk.len();
                    digest.update(&chunk);
                    file.write_all(&chunk).await.map_err(staging_error)?;
                }
                file.flush().await.map_err(staging_error)?;
                sample = Some((path, hex::encode(digest.finalize())));
            }
            _ => {
                return Err(Box::new(detail_err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "send exactly one review and one file",
                )));
            }
        }
    }
    match (review, sample) {
        (Some(review), Some((path, sha256))) => Ok(Sample {
            review,
            path,
            sha256,
        }),
        _ => Err(Box::new(detail_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "both review and file are required",
        ))),
    }
}
