//! Signed dictionary changes use the shared rebuild and audit transaction.

use axum::http::{Method, StatusCode};
use er_server::{AppState, pg};
use serde_json::{Value, json};

use crate::common;
use crate::pg_browser_datasets::{browser, call};

const ORIGIN: &str = "https://example.test";
const BASE: &str = "/api/orgs/alpha/datasets/default";

#[tokio::test]
async fn signed_dictionary_edits_publish_existing_files_and_audit_their_rebuild() {
    let Some(db) = common::fresh_db("browser_config_dictionaries").await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), "<main>Workspace</main>").unwrap();
    let lexicon = dir.path().join("lexicon.csv");
    let ignore = dir.path().join("ignore.csv");
    let paths = json!({"ER_LEXICON_PATH": lexicon, "ER_IGNORE_WORDS_PATH": ignore});
    let mut client = pg::connect(db.dsn()).await.unwrap();
    pg::ensure_schema(&mut client).await.unwrap();
    common::migrate_web_schema(&client).await;
    client
        .execute(
            "INSERT INTO public.orgs (id,name,config_path,state,env)
         VALUES ('alpha-id','alpha','config.yaml','active',$1)",
            &[&paths],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO public.datasets (id,org_id,name,entity_type,config_path,state,env)
         VALUES ('alpha-ds','alpha-id','default','person','config.yaml','active',$1)",
            &[&paths],
        )
        .await
        .unwrap();
    client.batch_execute(
        "INSERT INTO erweb.users (id,email,display_name,is_super_admin) VALUES
         ('viewer','viewer@fixture.example','Viewer',false),('staff','staff@fixture.example','Staff',true);
         INSERT INTO erweb.org_members (user_id,org,role) VALUES ('viewer','alpha','viewer');
         CREATE FUNCTION erweb.refuse_dictionary_audit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'fixture audit refusal'; END; $$;",
    ).await.unwrap();
    client
        .execute(
            "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at) VALUES
         ('viewer','viewer',$1,now()+interval '1 hour')",
            &[&pg::hash_secret("viewer")],
        )
        .await
        .unwrap();
    client.execute(
        "INSERT INTO erweb.sessions (id,user_id,token_hash,expires_at,impersonating_org,impersonated_role,impersonation_expires_at)
         VALUES ('staff-session','staff',$1,now()+interval '1 hour','alpha','steward',now()+interval '1 hour')",
        &[&pg::hash_secret("staff")],
    ).await.unwrap();
    let app = browser(
        AppState::with_pg("fixture-operator".into(), db.dsn().to_owned()),
        dir.path(),
        false,
    );
    let cases = [
        (
            "lexicon",
            lexicon,
            json!({"pairs":[{"variant_a":"Tony","variant_b":"Anthony"}]}),
            "variant_a,variant_b\nanthony,tony\n",
            "pairs",
        ),
        (
            "ignore-words",
            ignore,
            json!({"rows":[{"word":"PTY","dictionary":"legal_suffixes"}]}),
            "word,dictionary\npty,legal_suffixes\n",
            "rows",
        ),
    ];
    for (i, (name, path, changes, expected_file, field)) in cases.into_iter().enumerate() {
        std::fs::write(&path, "fixture prior file\n").unwrap();
        let endpoint = format!("{BASE}/{name}");
        for (actor, origin) in [("viewer", Some(ORIGIN)), ("staff", None)] {
            let (status, body) = call(
                &app,
                Method::PUT,
                &endpoint,
                Some(actor),
                origin,
                changes.clone(),
            )
            .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        }
        client.batch_execute(
            "CREATE TRIGGER refuse_dictionary_audit BEFORE INSERT ON erweb.audit
             FOR EACH ROW WHEN (NEW.action='impersonated.mutation') EXECUTE FUNCTION erweb.refuse_dictionary_audit();",
        ).await.unwrap();
        let (status, body) = call(
            &app,
            Method::PUT,
            &endpoint,
            Some("staff"),
            Some(ORIGIN),
            changes.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "fixture prior file\n"
        );
        let count: i64 = client
            .query_one(
                "SELECT count(*) FROM public.jobs WHERE org_id='alpha-id'",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(count, i as i64);
        client
            .batch_execute("DROP TRIGGER refuse_dictionary_audit ON erweb.audit")
            .await
            .unwrap();

        let (status, body) = call(
            &app,
            Method::PUT,
            &endpoint,
            Some("staff"),
            Some(ORIGIN),
            changes,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let job_id = body["apply_job"].as_str().unwrap();
        let job = pg::get_job(&client, "alpha-id", job_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(job.kind, "run_all_full");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected_file);
        let (status, read_back) = call(
            &app,
            Method::GET,
            &endpoint,
            Some("viewer"),
            None,
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{read_back}");
        assert_eq!(read_back[field], body[field]);
        let events = client.query(
            "SELECT detail FROM erweb.audit WHERE user_id='staff' AND session_id='staff-session'
             AND action='impersonated.mutation' AND detail->>'path'=$1",
            &[&format!("/v1/orgs/alpha/datasets/default/{name}")],
        ).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].get::<_, Value>(0)["method"], "PUT");
    }
}
