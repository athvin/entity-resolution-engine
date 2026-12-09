use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode, header};
use axum::{Extension, Router, routing::post};

const ENDPOINT: &str = "/api/site-analytics";
const CHOICE_COOKIE: &str = "er_privacy_v1=";
const PAGE_HEADER: &str = "x-dupezero-page";

pub(super) fn routes<S: Clone + Send + Sync + 'static>(dir: &Path) -> io::Result<Router<S>> {
    let pages: BTreeSet<String> = match std::fs::read(dir.join("marketing-paths.json")) {
        Ok(json) => serde_json::from_slice(&json)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?,
        // A local workspace-only build can run without the public site assets.
        Err(error) if error.kind() == ErrorKind::NotFound => BTreeSet::new(),
        Err(error) => return Err(error),
    };
    Ok(Router::new()
        .route(ENDPOINT, post(record))
        .layer(Extension(Arc::new(pages))))
}

fn unique_header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn consented(headers: &HeaderMap) -> bool {
    let choice = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|cookie| cookie.trim().strip_prefix(CHOICE_COOKIE));
    matches!(
        choice,
        Some("essential+pages" | "dataset+pages" | "analytics+pages" | "both+pages")
    )
}

async fn record(
    headers: HeaderMap,
    Extension(pages): Extension<Arc<BTreeSet<String>>>,
) -> StatusCode {
    if unique_header(&headers, "sec-fetch-site") != Some("same-origin") || !consented(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let Some(page) = unique_header(&headers, PAGE_HEADER).and_then(|path| pages.get(path)) else {
        return StatusCode::BAD_REQUEST;
    };
    // Emit the allowlisted page only. This event has no request fields.
    tracing::info!(parent: None, %page, "marketing.page_view");
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tower::ServiceExt;

    use super::*;

    fn fixture() -> Router {
        let release = tempfile::tempdir().unwrap();
        std::fs::write(
            release.path().join("marketing-paths.json"),
            br#"["/","/docs/api","/pricing"]"#,
        )
        .unwrap();
        routes(release.path()).unwrap()
    }

    async fn expect_status(app: &Router, site: &str, cookie: &str, page: &str, status: StatusCode) {
        let request = Request::post(ENDPOINT)
            .header("sec-fetch-site", site)
            .header(header::COOKIE, cookie)
            .header(PAGE_HEADER, page)
            .header(
                header::REFERER,
                "https://dupezero.com/pricing?campaign=private",
            )
            .body(Body::from("unused body"))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status, "{site} {cookie} {page}");
        assert!(
            to_bytes(response.into_body(), 1024)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn counts_only_an_allowed_same_origin_page_after_explicit_consent() {
        let app = fixture();
        let allowed = "er_privacy_v1=both+pages";
        for cookie in [
            "",
            "er_privacy_v1=both",
            "er_privacy_v1=both%2Bpages",
            "er_privacy_v1=essential; er_privacy_v1=both+pages",
        ] {
            expect_status(
                &app,
                "same-origin",
                cookie,
                "/pricing",
                StatusCode::FORBIDDEN,
            )
            .await;
        }
        for site in ["cross-site", "same-site", ""] {
            expect_status(&app, site, allowed, "/pricing", StatusCode::FORBIDDEN).await;
        }
        for page in [
            "",
            "/legal/terms",
            "/workspace/settings/usage",
            "/pricing?campaign=private",
        ] {
            expect_status(&app, "same-origin", allowed, page, StatusCode::BAD_REQUEST).await;
        }
        for (cookie, page) in [
            ("other=unrelated; er_privacy_v1=essential+pages", "/"),
            ("er_privacy_v1=dataset+pages", "/docs/api"),
            ("er_privacy_v1=analytics+pages", "/pricing"),
            (allowed, "/pricing"),
        ] {
            expect_status(&app, "same-origin", cookie, page, StatusCode::NO_CONTENT).await;
        }

        let request = Request::post(ENDPOINT)
            .header("sec-fetch-site", "same-origin")
            .header(header::COOKIE, allowed)
            .header(PAGE_HEADER, "/pricing")
            .header(PAGE_HEADER, "/docs/api")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(request).await.unwrap().status(),
            StatusCode::BAD_REQUEST
        );
    }
}
