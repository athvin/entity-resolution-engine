//! The signed workspace landing chooses a usable dataset and honors privacy choices.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use er_server::{AppState, pg};
use tower::ServiceExt;

use crate::{common, pg_browser_datasets::browser};

#[tokio::test]
async fn signed_workspace_landing_checks_live_datasets_and_privacy_preferences() {
    let Some(db) = common::fresh_db("browser_workspace_landing").await else {
        return;
    };
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .batch_execute(
            "INSERT INTO public.orgs (id,name,config_path)
               VALUES ('alpha-land','alpha','/fixture/alpha');
             INSERT INTO erweb.users (id,email,display_name)
               VALUES ('lander','lander@example.test','Lander');
             INSERT INTO erweb.org_members (user_id,org,role)
               VALUES ('lander','alpha','viewer');",
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at)
               VALUES ('landing-session','lander',$1,now()+interval '1 hour')",
            &[&pg::hash_secret("landing-token")],
        )
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("index.html"),
        "<main>Workspace</main>",
    )
    .unwrap();
    let web = browser(
        AppState::with_pg("fixture-operator".into(), db.dsn().to_owned()),
        directory.path(),
        false,
    );
    let visit = |cookie: &str| {
        web.clone().oneshot(
            Request::get("/alpha")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
    };
    let unsigned = visit("").await.unwrap();
    assert_eq!(unsigned.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(unsigned.headers()[header::LOCATION], "/login?next=%2Falpha");
    let session = "er_session=landing-token";
    let empty = visit(session).await.unwrap();
    assert_eq!(empty.headers()[header::LOCATION], "/alpha/datasets/new");

    client
        .batch_execute(
            "INSERT INTO public.datasets (id,org_id,name,config_path,state)
               VALUES ('landing-one','alpha-land','daily','/fixture/alpha','suspended'),
                      ('landing-doomed','alpha-land','obsolete','/fixture/alpha','purging');",
        )
        .await
        .unwrap();
    let only = visit(session).await.unwrap();
    assert_eq!(only.headers()[header::LOCATION], "/alpha/daily/dashboard");

    client
        .batch_execute(
            "INSERT INTO public.datasets (id,org_id,name,config_path,state)
               VALUES ('landing-two','alpha-land','weekly','/fixture/alpha','active');",
        )
        .await
        .unwrap();
    for (cookie, path) in [
        (
            "er_session=landing-token; er_privacy_v1=both+pages; er_last_ds_alpha=week%6Cy",
            "/alpha/weekly/dashboard",
        ),
        (
            "er_session=landing-token; er_privacy_v1=essential; er_last_ds_alpha=weekly",
            "/alpha/datasets",
        ),
        (
            "er_session=landing-token; er_privacy_v1=dataset; er_last_ds_alpha=obsolete",
            "/alpha/datasets",
        ),
    ] {
        let reply = visit(cookie).await.unwrap();
        assert_eq!(reply.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(reply.headers()[header::LOCATION], path);
        assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
    }
}
