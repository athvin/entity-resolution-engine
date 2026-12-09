//! Account and workspace decisions after the provider has verified the person.
use axum::http::{HeaderMap, StatusCode};
use chrono::Utc;
use er_entities::erweb::{audit, identities, invites, sessions, users};
use er_ids::{IdFactory, UlidFactory};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_postgres::Transaction;

use super::{Failure, Google, Intent, Purpose, Verified, local_path};
use crate::web_session::{self, Refusal};
use crate::{AppState, forwarded_traceparent_header, pg, web_password};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Decision {
    target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_max_age_seconds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_identity: Option<String>,
}

impl Decision {
    fn redirect(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            session_token: None,
            session_max_age_seconds: None,
            pending_identity: None,
        }
    }
}

enum Actor<'a> {
    Anonymous(Option<&'a str>),
    System(&'a str),
    Login(&'a str, bool),
    Session(&'a sessions::read::IdentityRow),
}

fn new_id() -> String {
    UlidFactory.new_id().to_ascii_lowercase()
}

async fn record(
    tx: &Transaction<'_>,
    trace: Option<&str>,
    actor: Actor<'_>,
    action: &str,
    detail: Value,
) -> Result<(), Refusal> {
    let normal = |staff| if staff { "super_admin" } else { "user" };
    let (user, role, view, session) = match actor {
        Actor::Anonymous(user) => (user.unwrap_or("anonymous"), "anonymous", false, None),
        Actor::System(user) => (user, "system", false, None),
        Actor::Login(user, staff) => (user, normal(staff), false, None),
        Actor::Session(actor) => {
            let acting = actor
                .acting_role
                .as_deref()
                .filter(|_| actor.acting_org.is_some() && actor.acting_expires_at.is_some());
            (
                actor.user_id.as_str(),
                acting.unwrap_or(normal(actor.super_admin)),
                acting.is_some(),
                Some(actor.session_id.as_str()),
            )
        }
    };
    audit::create::web_event(
        tx,
        &new_id(),
        user,
        None,
        role,
        view,
        action,
        &detail,
        trace,
        session,
    )
    .await?;
    Ok(())
}

async fn refused(
    tx: &Transaction<'_>,
    trace: Option<&str>,
    user: Option<&str>,
    reason: &str,
    target: String,
) -> Result<Decision, Refusal> {
    record(
        tx,
        trace,
        Actor::Anonymous(user),
        "auth.sso.failed",
        json!({"provider":"google","reason":reason}),
    )
    .await?;
    Ok(Decision::redirect(target))
}

pub(super) async fn failed(
    state: &AppState,
    headers: &HeaderMap,
    failure: Failure,
    intent: Option<&Intent>,
) -> Result<Decision, Refusal> {
    let mut db = web_session::store(state).await?;
    let tx = db.transaction().await?;
    let trace = forwarded_traceparent_header(headers);
    let (code, reason) = failure.reason();
    let decision = refused(
        &tx,
        trace.as_deref().and_then(|s| s.split('-').nth(1)),
        intent.and_then(|i| i.link_user_id.as_deref()),
        reason,
        format!("/login?error={code}"),
    )
    .await?;
    tx.commit().await?;
    Ok(decision)
}

pub(super) async fn finish(
    state: &AppState,
    google: &Google,
    headers: &HeaderMap,
    claims: &Verified,
    intent: &Intent,
) -> Result<Decision, Refusal> {
    let mut db = web_session::store(state).await?;
    let trace = forwarded_traceparent_header(headers);
    let trace = trace.as_deref().and_then(|s| s.split('-').nth(1));
    // The previous release can still write an identity without the subject lock.
    // Reread ownership after acquiring the account lock and retry a changed owner.
    for _ in 0..2 {
        let tx = db.transaction().await?;
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtext('erweb.sso.google'), hashtext($1))",
            &[&claims.subject],
        )
        .await?;
        let flow = AccountFlow {
            tx: &tx,
            google,
            claims,
            intent,
            trace,
        };
        let result = match intent.purpose {
            Purpose::Login => flow.login().await?,
            Purpose::Link => flow.link(headers).await?,
        };
        if let Some(result) = result {
            tx.commit().await?;
            return Ok(result);
        }
        tx.rollback().await?;
    }
    Err(Refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "internal",
        "the account was changing; sign in again".into(),
    ))
}

struct AccountFlow<'a, 't> {
    tx: &'a Transaction<'t>,
    google: &'a Google,
    claims: &'a Verified,
    intent: &'a Intent,
    trace: Option<&'a str>,
}

impl AccountFlow<'_, '_> {
    async fn owner(&self) -> Result<Option<identities::read::OwnerRow>, Refusal> {
        Ok(
            identities::read::owner(self.tx, self.claims.provider, &self.claims.subject)
                .await?
                .into_iter()
                .next(),
        )
    }

    async fn attach(&self, user: &str, signed_in: bool) -> Result<bool, Refusal> {
        Ok(identities::create::link(
            self.tx,
            &new_id(),
            user,
            self.claims.provider,
            &self.claims.subject,
            &self.claims.email,
            self.claims.hd.as_deref(),
            signed_in,
        )
        .await?
            == 1)
    }

    fn next(&self) -> Option<String> {
        self.intent
            .next
            .as_deref()
            .and_then(|p| local_path(p, &self.google.origin))
    }

    fn link_target(&self, value: &str) -> String {
        let next = self.next().unwrap_or_else(|| "/".into());
        let mut destination = self
            .google
            .origin
            .join(&next)
            .expect("validated local path");
        let others: Vec<_> = destination
            .query_pairs()
            .filter(|(key, _)| key != self.claims.provider)
            .map(|(key, val)| (key.into_owned(), val.into_owned()))
            .collect();
        destination
            .query_pairs_mut()
            .clear()
            .extend_pairs(others)
            .append_pair(self.claims.provider, value);
        super::path_and_query(&destination)
    }

    async fn link(&self, headers: &HeaderMap) -> Result<Option<Decision>, Refusal> {
        let expected = self.intent.link_user_id.as_deref();
        let actor = if let (Some(user), Ok(hash)) = (expected, web_session::token_hash(headers)) {
            web_password::lock_account(self.tx, user).await?;
            web_session::resolve(self.tx, &hash)
                .await?
                .filter(|actor| actor.user_id == user)
        } else {
            None
        };
        let Some(actor) = actor else {
            return Ok(Some(
                refused(
                    self.tx,
                    self.trace,
                    expected,
                    "link_session_mismatch",
                    "/login?error=sso_state".into(),
                )
                .await?,
            ));
        };
        if self.attach(&actor.user_id, false).await? {
            record(
                self.tx,
                self.trace,
                Actor::Session(&actor),
                "auth.identity.link",
                json!({"provider":self.claims.provider}),
            )
            .await?;
        } else {
            let Some(owner) = self.owner().await? else {
                return Ok(None);
            };
            if owner.user_id != actor.user_id {
                return Ok(Some(
                    refused(
                        self.tx,
                        self.trace,
                        Some(&actor.user_id),
                        "link_taken",
                        self.link_target("taken"),
                    )
                    .await?,
                ));
            }
        }
        Ok(Some(Decision::redirect(self.link_target("linked"))))
    }

    fn staff(&self) -> bool {
        let domain = self.google.staff_domain.as_str();
        !domain.is_empty()
            && self.claims.hd.as_deref() == Some(domain)
            && self
                .claims
                .email
                .rsplit_once('@')
                .is_some_and(|(user, d)| !user.is_empty() && d == domain)
    }

    async fn login(&self) -> Result<Option<Decision>, Refusal> {
        let Some(previous) = self.owner().await? else {
            return self.first_signin().await;
        };
        web_password::lock_account(self.tx, &previous.user_id).await?;
        if self.owner().await?.as_ref() != Some(&previous) {
            return Ok(None);
        }
        let Some(user) = users::read::signin_account(self.tx, &previous.user_id)
            .await?
            .into_iter()
            .next()
        else {
            return Ok(None);
        };
        if user.disabled {
            return Ok(Some(
                refused(
                    self.tx,
                    self.trace,
                    Some(&user.id),
                    "account_disabled",
                    "/login?error=sso_disabled".into(),
                )
                .await?,
            ));
        }
        identities::update::signed_in(self.tx, &previous.id, &user.id).await?;
        let (staff, absolute) = self.standing(&user).await?;
        let landing = if let Some(next) = self.next() {
            next
        } else if let Some(invite) = &self.intent.invite {
            format!("/invite/{invite}")
        } else if absolute {
            "/admin".into()
        } else {
            web_session::landing(self.tx, &user.id, staff).await?
        };
        let result = self.issue(&user.id, absolute, landing).await?;
        record(
            self.tx,
            None,
            Actor::Login(&user.id, staff),
            "auth.login",
            json!({"method":self.claims.provider}),
        )
        .await?;
        Ok(Some(result))
    }

    async fn standing(
        &self,
        user: &users::read::SigninAccountRow,
    ) -> Result<(bool, bool), Refusal> {
        let domain_grant =
            user.is_super_admin && user.super_admin_source.as_deref() == Some("google_domain");
        let eligible = self.staff();
        if domain_grant && !eligible {
            users::update::domain_grant(self.tx, false, &user.id).await?;
            sessions::delete::for_password(self.tx, &user.id, None).await?;
            self.staff_event(&user.id, "user.super_admin.revoked")
                .await?;
            return Ok((false, false));
        }
        if !user.is_super_admin && !user.has_password && eligible {
            users::update::domain_grant(self.tx, true, &user.id).await?;
            self.staff_event(&user.id, "user.super_admin.granted")
                .await?;
            return Ok((true, true));
        }
        Ok((user.is_super_admin, domain_grant))
    }

    async fn staff_event(&self, user: &str, action: &str) -> Result<(), Refusal> {
        record(
            self.tx,
            self.trace,
            Actor::System(user),
            action,
            json!({"reason":"google_domain"}),
        )
        .await
    }

    async fn issue(&self, user: &str, absolute: bool, target: String) -> Result<Decision, Refusal> {
        let token = pg::random_token(32);
        sessions::create::login(self.tx, &new_id(), user, &pg::hash_secret(&token), absolute)
            .await?;
        Ok(Decision {
            session_token: Some(token),
            session_max_age_seconds: absolute.then_some(43_200),
            ..Decision::redirect(target)
        })
    }

    async fn first_event(&self, path: &str, org: Option<&str>) -> Result<(), Refusal> {
        record(
            self.tx,
            self.trace,
            Actor::Anonymous(None),
            "auth.first_signin",
            json!({"provider":self.claims.provider,"path":path,"org":org}),
        )
        .await
    }

    async fn route(
        &self,
        path: &str,
        target: &str,
        org: Option<&str>,
        hold: bool,
        invite: Option<&str>,
    ) -> Result<Decision, Refusal> {
        self.first_event(path, org).await?;
        let mut decision = Decision::redirect(target);
        if hold {
            let claims = self.claims;
            let pending = json!({"provider":claims.provider,"sub":claims.subject,"email":claims.email,"name":claims.name,"hd":claims.hd,"invite":invite});
            decision.pending_identity = Some(
                self.google
                    .pending_key
                    .seal(&pending, Utc::now().timestamp_millis() + 900_000)
                    .ok_or_else(|| {
                        Refusal(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "internal",
                            "the verified sign-in could not be held".into(),
                        )
                    })?,
            );
        }
        Ok(decision)
    }

    async fn first_signin(&self) -> Result<Option<Decision>, Refusal> {
        let email = &self.claims.email;
        if self.staff() {
            let id = new_id();
            if users::create::google_staff(
                self.tx,
                &id,
                email,
                self.claims.name.as_deref().unwrap_or(email),
            )
            .await?
                == 0
            {
                if self.owner().await?.is_some() {
                    return Ok(None);
                }
                return Ok(Some(
                    self.route(
                        "password_conflict",
                        "/login?error=sso_password_account",
                        None,
                        false,
                        None,
                    )
                    .await?,
                ));
            }
            if !self.attach(&id, true).await? {
                return Ok(None);
            }
            self.staff_event(&id, "user.super_admin.granted").await?;
            self.first_event("staff", None).await?;
            return Ok(Some(self.issue(&id, true, "/admin".into()).await?));
        }
        let now = Utc::now();
        if let Some(token) = &self.intent.invite
            && let Some(invite) = invites::read::pending_token(self.tx, &pg::hash_secret(token))
                .await?
                .first()
        {
            let decision = if invite.email == *email {
                let path = if invite.expires_at > now {
                    "invite_link"
                } else {
                    "invite_expired"
                };
                self.route(path, "/join", Some(&invite.org), true, Some(token))
                    .await?
            } else {
                self.route(
                    "invite_other_email",
                    "/login?error=sso_invite_email",
                    Some(&invite.org),
                    false,
                    None,
                )
                .await?
            };
            return Ok(Some(decision));
        }
        let offers = invites::read::pending_email(self.tx, email).await?;
        if let Some(offer) = offers.iter().find(|o| o.expires_at > now) {
            return Ok(Some(
                self.route("invite_email", "/join", Some(&offer.org), true, None)
                    .await?,
            ));
        }
        if let Some(offer) = offers.first() {
            return Ok(Some(
                self.route("invite_expired", "/join", Some(&offer.org), true, None)
                    .await?,
            ));
        }
        let decision = if !users::read::id_by_email(self.tx, email).await?.is_empty() {
            self.route(
                "password_conflict",
                "/login?error=sso_password_account",
                None,
                false,
                None,
            )
            .await?
        } else if self.google.self_serve {
            self.route("founder", "/welcome", None, true, None).await?
        } else {
            self.route("no_access", "/login?error=sso_no_access", None, false, None)
                .await?
        };
        Ok(Some(decision))
    }
}
