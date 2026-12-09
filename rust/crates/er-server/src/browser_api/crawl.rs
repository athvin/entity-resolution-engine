//! The published crawler policy and sitemap travel with the static website.

use std::path::Path;

use axum::Router;
use axum::body::Bytes;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;

use crate::AppState;

pub(super) fn routes(dir: &Path, origin: &str) -> Router<AppState> {
    let files = dir.join("crawl");
    let published_origin = std::fs::read_to_string(files.join("origin.txt"));
    let policy = if published_origin.is_ok_and(|published| published.trim() == origin) {
        "robots.txt"
    } else {
        "robots-preview.txt"
    };
    let robots = std::fs::read(files.join(policy)).map_or_else(
        |_| Bytes::from_static(b"User-Agent: *\nDisallow: /\n"),
        Bytes::from,
    );
    let sitemap = std::fs::read(files.join("sitemap.xml"))
        .ok()
        .map(Bytes::from);
    Router::new()
        .route(
            "/robots.txt",
            get(move || async move { ([(header::CONTENT_TYPE, "text/plain")], robots) }),
        )
        .route(
            "/sitemap.xml",
            get(move || async move {
                match sitemap {
                    Some(xml) => ([(header::CONTENT_TYPE, "application/xml")], xml).into_response(),
                    None => StatusCode::NOT_FOUND.into_response(),
                }
            }),
        )
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Method, Request};
    use tower::ServiceExt;

    use super::*;
    use crate::browser_api::{BrowserConfig, app};

    #[tokio::test]
    async fn serves_the_packaged_policy_for_the_configured_origin() {
        let release = tempfile::tempdir().unwrap();
        let files = release.path().join("crawl");
        std::fs::create_dir(&files).unwrap();
        std::fs::write(release.path().join("index.html"), "<main>Workspace</main>").unwrap();
        let published = "User-Agent: *\nAllow: /\n\nSitemap: https://example.test/sitemap.xml\n";
        let preview = "User-Agent: *\nDisallow: /\n";
        let sitemap = "<urlset><url><loc>https://example.test/docs/api</loc></url></urlset>";
        std::fs::write(files.join("origin.txt"), "https://example.test\n").unwrap();
        std::fs::write(files.join("robots.txt"), published).unwrap();
        std::fs::write(files.join("robots-preview.txt"), preview).unwrap();
        std::fs::write(files.join("sitemap.xml"), sitemap).unwrap();
        for (origin, robots) in [
            ("https://example.test", published),
            ("https://preview.example.test", preview),
        ] {
            let browser = app(
                AppState::new("operator-test".into()),
                release.path(),
                BrowserConfig {
                    origin: origin.into(),
                    asset_dir: None,
                    insecure_cookies: false,
                    tours: false,
                    fixture_tours: false,
                    contact_intake: false,
                },
            )
            .unwrap();
            for (path, content_type, bytes) in [
                ("/robots.txt", "text/plain", robots),
                ("/sitemap.xml", "application/xml", sitemap),
            ] {
                for method in [Method::GET, Method::HEAD] {
                    let response = browser
                        .clone()
                        .oneshot(
                            Request::builder()
                                .method(method.clone())
                                .uri(path)
                                .body(Body::empty())
                                .unwrap(),
                        )
                        .await
                        .unwrap();
                    assert_eq!(response.status(), StatusCode::OK);
                    assert_eq!(response.headers()[header::CONTENT_TYPE], content_type);
                    assert_eq!(
                        response.headers()[header::CACHE_CONTROL],
                        "public, max-age=0, must-revalidate"
                    );
                    let data = to_bytes(response.into_body(), 4096).await.unwrap();
                    assert_eq!(
                        data.as_ref(),
                        if method == Method::HEAD {
                            b""
                        } else {
                            bytes.as_bytes()
                        }
                    );
                }
            }
        }
    }
}
