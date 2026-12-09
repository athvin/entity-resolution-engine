//! Website contact intake and durable delivery to the two monitored inboxes.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use er_entities::contact_submission::{ContactSubmission, create, delete, read, update};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::mail::{self, ContactSendOutcome, Mailer, Rendered};
use crate::{AppState, pg};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    pub(crate) id: String,
    topic: Topic,
    name: String,
    email: String,
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Topic {
    General,
    Support,
}

impl Topic {
    fn as_str(&self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Support => "support",
        }
    }
}

fn valid_email(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    address.len() <= 254
        && !local.is_empty()
        && local
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'_' | b'+' | b'-' | b'\''))
        && domain.contains('.')
        && domain.split('.').all(|part| {
            !part.is_empty()
                && part.as_bytes()[0].is_ascii_alphanumeric()
                && part.as_bytes()[part.len() - 1].is_ascii_alphanumeric()
                && part
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
        })
}

fn validated(data: &Submission) -> bool {
    Uuid::parse_str(&data.id).is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == data.id)
        && !data.name.trim().is_empty()
        && data.name.trim().encode_utf16().count() <= 120
        && data.message.trim().encode_utf16().count() <= 2_000
        && !data.name.chars().any(char::is_control)
        && !data
            .message
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        && valid_email(&data.email)
}

fn db_problem() -> StatusCode {
    tracing::error!(
        er.contact_problem = "database",
        "contact submission database unavailable"
    );
    StatusCode::SERVICE_UNAVAILABLE
}

fn contact_available(state: &AppState) -> bool {
    state.contact_queue_url.is_some() && state.mail.supports_contact()
}

fn valid_browser_email(address: &str) -> bool {
    let Some((local, domain)) = address.split_once('@') else {
        return false;
    };
    let Some((_, suffix)) = domain.rsplit_once('.') else {
        return false;
    };
    // Keep the website form's existing email contract as well as the sender's
    // address restrictions in `valid_email`.
    !local.starts_with('.')
        && !local.ends_with(['.', '\''])
        && !local.contains("..")
        && suffix.len() >= 2
        && suffix.bytes().all(|ch| ch.is_ascii_alphabetic())
        && valid_email(address)
}

pub(crate) async fn accept_browser_contact(
    state: &AppState,
    mut submission: Submission,
) -> Result<String, StatusCode> {
    submission.name = submission.name.trim().into();
    submission.message = submission.message.trim().into();
    if !valid_browser_email(&submission.email) || !validated(&submission) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    if !contact_available(state) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    store_validated(state, &submission).await?;
    Ok(submission.id)
}

pub(crate) async fn queue_website_contact(
    state: &AppState,
    params: BTreeMap<String, Value>,
) -> Response {
    if !contact_available(state) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let Ok(data) =
        serde_json::from_value(params.into_iter().collect::<serde_json::Map<_, _>>().into())
    else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    if !validated(&data) {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    match store_validated(state, &data).await {
        Ok(()) => (StatusCode::ACCEPTED, axum::Json(json!({}))).into_response(),
        Err(code) => code.into_response(),
    }
}

async fn store_validated(state: &AppState, data: &Submission) -> Result<(), StatusCode> {
    let client = db_client(state).await?;
    let id = &data.id;
    let topic = data.topic.as_str();
    let name = data.name.trim();
    let message = data.message.trim();
    let inserted = create::accept(&client, id, topic, name, &data.email, message)
        .await
        .map_err(|_| db_problem())?;
    if !inserted.is_empty() {
        return Ok(());
    }
    let previous = read::by_id(&client, id)
        .await
        .map_err(|_| db_problem())?
        .into_iter()
        .next();
    if previous.is_some_and(|row| {
        row.topic == topic
            && row.name == name
            && row.reply_email == data.email
            && row.message == message
    }) {
        Ok(())
    } else {
        Err(StatusCode::CONFLICT)
    }
}

/// Inspect or recover an inquiry from the operator execution environment.
///
/// # Errors
/// Reports invalid arguments, missing receipts, or an unavailable control database.
pub async fn operator_command(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [action, receipt] = args else {
        return Err(
            "usage: er-server contact <inspect|retry-undelivered|resolve-delivered> <receipt>"
                .into(),
        );
    };
    if Uuid::parse_str(receipt).is_err() {
        return Err("invalid contact receipt".into());
    }
    let dsn = std::env::var("ER_PG_DSN")?;
    let client = pg::connect(&dsn)
        .await
        .map_err(|_| "contact submission database unavailable")?;
    match action.as_str() {
        "inspect" => {
            let rows = read::by_id(&client, receipt)
                .await
                .map_err(|_| "contact submission lookup failed")?;
            let row = rows.first().ok_or("contact receipt not found")?;
            println!("{}", serde_json::to_string_pretty(row)?);
        }
        "retry-undelivered" | "resolve-delivered" => {
            let state = if action == "retry-undelivered" {
                "pending"
            } else {
                "resolved"
            };
            let rows = update::recover(&client, receipt, state)
                .await
                .map_err(|_| "contact submission recovery failed")?;
            if rows.is_empty() {
                return Err("no failed or uncertain submission matches that receipt".into());
            }
            println!("{receipt} {state}");
        }
        _ => return Err("unknown contact action".into()),
    }
    Ok(())
}

async fn db_client(state: &AppState) -> Result<tokio_postgres::Client, StatusCode> {
    let dsn = state.dsn.as_deref().ok_or_else(db_problem)?;
    pg::connect(dsn).await.map_err(|_| db_problem())
}

fn destination(topic: &str) -> (&'static str, &'static str) {
    if topic == "support" {
        (
            "support@dupezero.com",
            "DupeZero product and account inquiry",
        )
    } else {
        ("info@dupezero.com", "DupeZero general inquiry")
    }
}

async fn deliver(
    client: &tokio_postgres::Client,
    mailer: &Mailer,
    row: &ContactSubmission,
) -> Result<(), tokio_postgres::Error> {
    let (to, subject) = destination(&row.topic);
    let rendered = Rendered {
        subject: format!("{subject} [{}]", row.id),
        body: format!(
            "{}\n\nFrom: {} <{}>\nReference: {}\n",
            row.message, row.name, row.reply_email, row.id
        ),
    };
    let outcome = mailer
        .send_contact(to, &row.reply_email, &row.id, row.attempt, &rendered)
        .await;
    let (status, error) = match outcome {
        ContactSendOutcome::Submitted => ("submitted", ""),
        ContactSendOutcome::Retry(reason) => ("retry", reason),
        ContactSendOutcome::Failed(reason) => ("failed", reason),
        ContactSendOutcome::Uncertain => ("uncertain", "send_outcome_unknown"),
    };
    report_unresolved(&update::settle(client, &row.id, row.attempt, status, error).await?);
    Ok(())
}

fn report_unresolved(rows: &[ContactSubmission]) {
    for row in rows
        .iter()
        .filter(|row| matches!(row.state.as_str(), "failed" | "uncertain"))
    {
        tracing::error!(er.contact_problem = "delivery", receipt = %row.id,
            "contact submission needs operator follow-up");
    }
}

#[derive(Deserialize)]
struct SesEvent {
    #[serde(rename = "eventType")]
    kind: String,
    mail: SesMail,
}

#[derive(Deserialize)]
struct SesMail {
    tags: SesTags,
}

#[derive(Deserialize)]
struct SesTags {
    contact_submission: Vec<String>,
    contact_attempt: Vec<String>,
}

impl SesEvent {
    fn settlement(&self) -> Option<(&str, i64, &'static str, &'static str)> {
        let id = self.mail.tags.contact_submission.first()?;
        let attempt = self.mail.tags.contact_attempt.first()?.parse().ok()?;
        let (state, reason) = match self.kind.as_str() {
            "Delivery" => ("delivered", ""),
            "Bounce" => ("failed", "ses_bounce"),
            "Reject" => ("failed", "ses_reject"),
            _ => return None,
        };
        Some((id, attempt, state, reason))
    }
}

async fn apply_events(
    client: &tokio_postgres::Client,
    sqs: &aws_sdk_sqs::Client,
    queue: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let pending = sqs
        .receive_message()
        .queue_url(queue)
        .max_number_of_messages(10)
        .wait_time_seconds(1)
        .send()
        .await?;
    for message in pending.messages() {
        if let Some(event) = message
            .body()
            .and_then(|body| serde_json::from_str::<SesEvent>(body).ok())
        {
            if let Some((id, attempt, state, reason)) = event.settlement() {
                report_unresolved(
                    &update::provider_event(client, id, attempt, state, reason).await?,
                );
            } else if event.kind == "DeliveryDelay"
                && let Some(id) = event.mail.tags.contact_submission.first()
                && Uuid::parse_str(id).is_ok()
            {
                // Keep the original deadline so a prolonged delay still pages.
                tracing::warn!(receipt = %id, "SES deferred delivery of a contact submission");
            }
        } else {
            tracing::error!(
                er.contact_problem = "event_format",
                "unrecognized contact delivery event"
            );
        }
        if let Some(handle) = message.receipt_handle() {
            sqs.delete_message()
                .queue_url(queue)
                .receipt_handle(handle)
                .send()
                .await?;
        }
    }
    Ok(())
}

/// Start the delivery loop when the control database, SES and its event queue are configured.
#[must_use]
pub fn spawn_worker(state: &AppState) -> Option<tokio::task::JoinHandle<()>> {
    let dsn = state.dsn.clone()?;
    let queue = state.contact_queue_url.clone()?;
    if !state.mail.supports_contact() {
        tracing::warn!("contact delivery queue configured without an active SES configuration set");
        return None;
    }
    let mailer = state.mail.clone();
    Some(tokio::spawn(async move { run(&dsn, mailer, &queue).await }))
}

async fn run(dsn: &str, mailer: std::sync::Arc<Mailer>, queue: &str) {
    let sqs = aws_sdk_sqs::Client::new(&mail::aws_mail_config().await);
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    let mut client: Option<tokio_postgres::Client> = None;
    let mut purge_at = tokio::time::Instant::now();
    let mut observe_at = purge_at;
    loop {
        interval.tick().await;
        if client
            .as_ref()
            .is_none_or(tokio_postgres::Client::is_closed)
        {
            client = pg::connect(dsn).await.ok();
        }
        let Some(client) = &client else {
            let _ = db_problem();
            er_obs::operational::contact_attention(1);
            continue;
        };
        let events_available = matches!(
            tokio::time::timeout(Duration::from_secs(10), apply_events(client, &sqs, queue)).await,
            Ok(Ok(()))
        );
        if !events_available {
            tracing::error!(
                er.contact_problem = "event_queue",
                "contact delivery events unavailable"
            );
        }
        let deliveries_available = run_batch(client, &mailer).await.is_ok();
        if !deliveries_available {
            let _ = db_problem();
        }
        let now = tokio::time::Instant::now();
        if now >= observe_at {
            let count = match read::needs_attention(client).await {
                Ok(rows) if events_available && deliveries_available => rows
                    .first()
                    .and_then(|row| row.total)
                    .and_then(|count| u64::try_from(count).ok())
                    .unwrap_or(1),
                _ => 1,
            };
            er_obs::operational::contact_attention(count);
            observe_at = now + Duration::from_secs(30);
        }
        if now >= purge_at {
            if delete::purge(client).await.is_err() {
                let _ = db_problem();
            }
            purge_at = tokio::time::Instant::now() + Duration::from_secs(3_600);
        }
    }
}

async fn run_batch(
    client: &tokio_postgres::Client,
    mailer: &Mailer,
) -> Result<(), tokio_postgres::Error> {
    report_unresolved(&update::expire(client).await?);
    for _ in 0..8 {
        let Some(row) = update::claim(client).await?.into_iter().next() else {
            break;
        };
        deliver(client, mailer, &row).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_addresses_are_fixed_and_reply_address_is_single() {
        assert_eq!(destination("general").0, "info@dupezero.com");
        assert_eq!(destination("support").0, "support@dupezero.com");
        assert!(valid_email("user+support@company.example"));
        assert!(!valid_email("user@company.example,other@company.example"));
        assert!(!valid_email(
            "user@company.example\r\nCc:other@company.example"
        ));
        assert!(!valid_email("Visitor <user@company.example>"));
    }

    #[test]
    fn delivery_is_matched_to_the_tagged_attempt() {
        let event = serde_json::from_value::<SesEvent>(json!({
            "eventType": "Delivery",
            "mail": { "tags": { "contact_submission": ["receipt-id"], "contact_attempt": ["2"] } }
        }))
        .expect("delivery event");
        assert_eq!(event.settlement(), Some(("receipt-id", 2, "delivered", "")));
    }
}
