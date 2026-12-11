use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;

use axum::extract::{OriginalUri, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{Redirect, Response};
use axum::{Router, routing::get};
use base64::{Engine, engine::general_purpose::STANDARD};
use tower_http::services::{ServeDir, ServeFile};

use super::BROWSER_CSP;
use crate::browser_assets::MarketingManifest;

pub(super) fn routes<S: Clone + Send + Sync + 'static>(
    workspace: &Path,
    archived_workspace_assets: Option<&Path>,
) -> io::Result<Router<S>> {
    let marketing = workspace.join("marketing");
    let Some(release) = MarketingManifest::load(&marketing)? else {
        // Workspace-only builds and an older web image still serve workspace pages.
        return Ok(Router::new());
    };
    let assets = archived_workspace_assets
        .and_then(Path::parent)
        .map_or_else(
            || marketing.join("assets"),
            |archive| archive.join("marketing"),
        );
    if !assets.join(release.static_path()).is_dir() {
        return Err(io::Error::new(
            ErrorKind::NotFound,
            format!("marketing assets not staged for {}", release.release),
        ));
    }

    let indexed: BTreeSet<String> =
        serde_json::from_slice(&std::fs::read(workspace.join("marketing-paths.json"))?)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
    let mut routes = Router::new();
    let mut policies = BTreeMap::new();
    for page in release.pages {
        let name = page
            .path
            .strip_prefix('/')
            .ok_or_else(|| invalid_page(&page.path))?;
        if page.path != "/"
            && !name.split('/').all(|segment| {
                !segment.is_empty()
                    && segment.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            })
        {
            return Err(invalid_page(&page.path));
        }
        if page.path == "/docs/api" || !indexed.contains(&page.path) {
            return Err(invalid_page(&page.path));
        }
        let document = if name.is_empty() {
            marketing.join("pages/index.html")
        } else {
            marketing.join(format!("pages/{name}.html"))
        };
        let metadata = std::fs::symlink_metadata(&document)?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(invalid_page(&page.path));
        }
        let policy =
            document_policy(&page.script_hashes).ok_or_else(|| invalid_page(&page.path))?;
        if policies.insert(page.path.clone(), policy).is_some() {
            return Err(invalid_page(&page.path));
        }
        routes = routes.route_service(&page.path, ServeFile::new(document).precompressed_gzip());
    }
    if !policies.contains_key("/")
        || policies.keys().map(String::as_str).ne(indexed
            .iter()
            .filter_map(|path| (path != "/docs/api").then_some(path.as_str())))
    {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "marketing manifest does not match the public sitemap",
        ));
    }
    let routes = routes.layer(from_fn_with_state(Arc::new(policies), page_headers));

    let public = marketing.join("public");
    let mut routes = routes
        .route("/how-it-works", get(how_it_works))
        .nest_service(
            "/app-assets/marketing",
            ServeDir::new(assets)
                .append_index_html_on_directories(false)
                .precompressed_gzip(),
        );
    for name in ["favicon.ico", "icon.svg", "opengraph-image.png"] {
        let file = public.join(name);
        if !std::fs::symlink_metadata(&file)?.is_file() {
            return Err(invalid_page(name));
        }
        routes = routes.route_service(&format!("/{name}"), ServeFile::new(file));
    }
    for name in ["brand", "samples", "screenshots"] {
        let dir = public.join(name);
        if !std::fs::symlink_metadata(&dir)?.is_dir() {
            return Err(invalid_page(name));
        }
        routes = routes.nest_service(
            &format!("/{name}"),
            ServeDir::new(dir).append_index_html_on_directories(false),
        );
    }
    Ok(routes)
}

async fn how_it_works(OriginalUri(uri): OriginalUri) -> Redirect {
    let destination = uri.query().filter(|query| !query.is_empty()).map_or_else(
        || "/product#how-it-works".to_owned(),
        |query| format!("/product?{query}#how-it-works"),
    );
    Redirect::permanent(&destination)
}

fn invalid_page(path: &str) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!("invalid marketing page {path:?}"),
    )
}

fn document_policy(hashes: &[String]) -> Option<HeaderValue> {
    let mut scripts = String::from("script-src 'self'");
    for hash in hashes {
        if STANDARD.decode(hash).ok()?.len() != 32 {
            return None;
        }
        scripts.push_str(" 'sha256-");
        scripts.push_str(hash);
        scripts.push('\'');
    }
    HeaderValue::from_str(&BROWSER_CSP.replacen("script-src 'self'", &scripts, 1)).ok()
}

async fn page_headers(
    State(policies): State<Arc<BTreeMap<String, HeaderValue>>>,
    request: Request,
    next: Next,
) -> Response {
    let policy = policies.get(request.uri().path());
    let mut response = next.run(request).await;
    if (response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED)
        && let Some(policy) = policy
    {
        response
            .headers_mut()
            .insert(header::CONTENT_SECURITY_POLICY, policy.clone());
    }
    response
}

#[cfg(test)]
mod tests {
    use std::fs;

    use axum::body::{Body, to_bytes};
    use axum::middleware::from_fn;
    use serde_json::json;
    use tower::ServiceExt;

    use super::*;

    const OLD: &str = "11111111111111111111111111111111";
    const NEW: &str = "22222222222222222222222222222222";

    fn artifact(root: &Path, release: &str) -> String {
        let marketing = root.join("marketing");
        let pages = marketing.join("pages");
        let chunks = marketing.join(format!("assets/{release}/_next/static/chunks"));
        fs::create_dir_all(&pages).unwrap();
        fs::create_dir_all(&chunks).unwrap();
        fs::create_dir(root.join("assets")).unwrap();
        fs::write(root.join("assets/workspace.js"), b"workspace").unwrap();
        for name in ["brand", "samples", "screenshots"] {
            fs::create_dir_all(marketing.join("public").join(name)).unwrap();
        }
        for name in ["favicon.ico", "icon.svg", "opengraph-image.png"] {
            fs::write(marketing.join("public").join(name), name).unwrap();
        }
        fs::write(pages.join("index.html"), release).unwrap();
        fs::write(pages.join("pricing.html"), b"pricing").unwrap();
        fs::write(chunks.join("page.js"), release).unwrap();
        fs::write(
            root.join("marketing-paths.json"),
            br#"["/pricing","/","/docs/api"]"#,
        )
        .unwrap();

        let hash = STANDARD.encode([release.as_bytes()[0]; 32]);
        let release_manifest = json!({
            "release": release,
            "pages": [
                { "path": "/", "scriptHashes": [&hash] },
                { "path": "/pricing", "scriptHashes": [STANDARD.encode([77; 32])] },
            ],
        });
        fs::write(
            marketing.join("manifest.json"),
            release_manifest.to_string(),
        )
        .unwrap();
        hash
    }

    async fn get(app: &Router, url: &str) -> Response {
        app.clone()
            .oneshot(Request::get(url).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn marketing_pages_have_their_own_policy_and_both_releases_keep_their_assets() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let archive = tempfile::tempdir().unwrap();
        let old_hash = artifact(old.path(), OLD);
        let new_hash = artifact(new.path(), NEW);
        std::thread::scope(|jobs| {
            for root in [&old, &new, &new] {
                jobs.spawn(|| {
                    crate::browser_assets::publish(&root.path().join("assets"), archive.path())
                        .unwrap();
                });
            }
        });
        let archived_workspace = archive.path().join("assets");
        for (root, active, hash) in [(&old, OLD, &old_hash), (&new, NEW, &new_hash)] {
            let app = routes(root.path(), Some(&archived_workspace))
                .unwrap()
                .layer(from_fn(super::super::browser_headers));
            let page = get(&app, "/").await;
            assert_eq!(page.status(), StatusCode::OK);
            assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
            let policy = page.headers()[header::CONTENT_SECURITY_POLICY].clone();
            let value = policy.to_str().unwrap();
            assert!(value.contains(&format!("script-src 'self' 'sha256-{hash}'")));
            assert!(value.contains("frame-ancestors 'none'"));
            assert_eq!(
                to_bytes(page.into_body(), 128).await.unwrap().as_ref(),
                active.as_bytes()
            );

            let other = get(&app, "/pricing").await;
            assert_ne!(other.headers()[header::CONTENT_SECURITY_POLICY], policy);
            let redirect = get(&app, "/how-it-works?source=static-check").await;
            assert_eq!(redirect.status(), StatusCode::PERMANENT_REDIRECT);
            assert_eq!(
                redirect.headers()[header::LOCATION],
                "/product?source=static-check#how-it-works"
            );
            assert_eq!(
                get(&app, "/pricing.txt").await.status(),
                StatusCode::NOT_FOUND
            );
            assert_eq!(get(&app, "/docs/api").await.status(), StatusCode::NOT_FOUND);
            for release in [OLD, NEW] {
                let asset = get(
                    &app,
                    &format!("/app-assets/marketing/{release}/_next/static/chunks/page.js"),
                )
                .await;
                assert_eq!(asset.status(), StatusCode::OK);
                assert_eq!(
                    asset.headers()[header::CACHE_CONTROL],
                    "public, max-age=31536000, immutable"
                );
                assert_eq!(
                    to_bytes(asset.into_body(), 128).await.unwrap().as_ref(),
                    release.as_bytes()
                );
            }
        }

        let changed = new.path().join(format!(
            "marketing/assets/{NEW}/_next/static/chunks/page.js"
        ));
        fs::write(changed, b"a collision").unwrap();
        let error =
            crate::browser_assets::publish(&new.path().join("assets"), archive.path()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
        let request = routes::<()>(new.path(), None).unwrap();
        assert_eq!(get(&request, "/pricing").await.status(), StatusCode::OK);
        fs::write(new.path().join("marketing/manifest.json"), format!(r#"{{"release":"{NEW}","pages":[{{"path":"/","scriptHashes":["'unsafe-inline'"]}}]}}"#)).unwrap();
        assert_eq!(
            routes::<()>(new.path(), None).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }
}
