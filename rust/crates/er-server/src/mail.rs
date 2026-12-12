//! Outbound email: the one path the platform has.
//!
//! The BFF relays account messages through the operator-only `POST /v1/email`.
//! Website inquiries are accepted into the contact queue before using the
//! same SES transport and their delivery is reconciled asynchronously.
//!
//! Account email is synchronous. An unavailable backend returns 503, so an
//! invite caller can provide a link directly and password reset can preserve
//! its enumeration-safe response. Run reports instead use the durable outbox:
//! settlement records messages atomically, and the dispatcher drains them later.
//!
//! **Transport is the SES API, not SES's SMTP interface.** The SMTP interface
//! cannot accept credentials derived from temporary ones, which is the whole
//! reason a second long-lived IAM access key was ever considered. Signing the
//! API call with the pod's EKS
//! Pod Identity credentials takes that exit before the credential existed.
//!
//! Bodies are plain text assembled by `format!`. No template engine: there are
//! a handful of them, each a few lines, and the alternative is a dependency
//! plus a directory of files that can drift from the `params` its caller sends.
//! A template's required params are named in one place — [`render`] — and a
//! missing one is a 422 the caller sees immediately, not a blank in an email
//! someone already received.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// A message as the BFF relays it. Mirrors `relayEmail`'s body exactly.
#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    /// The recipient address.
    pub to: String,
    /// Which template to render (`invite`, `password_reset`, `signup_verify`,
    /// `run_report`).
    pub template: String,
    /// Template parameters; what is required depends on the template.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// The tenant this message is about, when it is about one. Carried for the
    /// audit trail, never rendered.
    #[serde(default)]
    pub org: Option<String>,
}

/// Why a send did not happen. Each maps to one status in the route.
#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// No such template, or a required parameter was missing — the caller's bug,
    /// and fixable only by the caller. 422.
    #[error("{0}")]
    Invalid(String),
    /// Email is not configured in this environment. 503: the relay turns this
    /// into `false` and every caller already has a fallback.
    #[error("email is not configured in this environment")]
    NotConfigured,
    /// SES accepted the request and refused the message, or the call failed.
    /// 502. The cause is reached through `.source()`.
    #[error("sending through SES")]
    Transport {
        #[from]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

/// A rendered message, ready to hand to a transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The subject line.
    pub subject: String,
    /// The plain-text body.
    pub body: String,
}

/// Pull a required string parameter, or name the one that is missing.
fn required<'a>(params: &'a BTreeMap<String, Value>, key: &str) -> Result<&'a str, MailError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| MailError::Invalid(format!("template parameter {key:?} is required")))
}

/// Render a template. The single place a template's required parameters are
/// declared, so adding one cannot be forgotten in the caller.
///
/// Unknown templates are an error rather than a generic fallback: a typo in a
/// `template:` string should fail loudly at the relay, not deliver a blank
/// message that looks sent.
pub fn render(message: &Message) -> Result<Rendered, MailError> {
    let params = &message.params;
    match message.template.as_str() {
        "invite" => {
            let org = required(params, "org")?;
            let role = required(params, "role")?;
            let invited_by = required(params, "invited_by")?;
            let link = required(params, "link")?;
            Ok(Rendered {
                subject: format!("You have been invited to {org} on DupeZero"),
                body: format!(
                    "{invited_by} invited you to the {org} workspace on DupeZero as \
                     {role}.\n\nAccept the invitation:\n{link}\n\nThe link expires in seven \
                     days. If you were not expecting this, you can ignore this message.\n"
                ),
            })
        }
        "password_reset" => {
            let link = required(params, "link")?;
            Ok(Rendered {
                subject: "Reset your DupeZero password".to_string(),
                body: format!(
                    "Someone asked to reset the password for this address on \
                     DupeZero.\n\nChoose a new password:\n{link}\n\nThe link expires in one \
                     hour and can be used once. If this was not you, no action is needed — \
                     your password has not changed.\n"
                ),
            })
        }
        "signup_verify" => {
            let workspace = required(params, "workspace")?;
            let link = required(params, "link")?;
            Ok(Rendered {
                subject: format!("Confirm your email to create {workspace}"),
                body: format!(
                    "Confirm this address to finish creating the {workspace} workspace on \
                     DupeZero.\n\nConfirm and open your workspace:\n{link}\n\nThe link \
                     expires in 24 hours. Nothing is created until you confirm, and the \
                     workspace name is not held past that. If you did not request this, you \
                     can ignore this message.\n"
                ),
            })
        }
        "run_report" => {
            let org = required(params, "org")?;
            let kind = required(params, "kind")?;
            let state = required(params, "state")?;
            let job_id = required(params, "job_id")?;
            // Optional, because what a report can say depends on how the job
            // ended: a failure has an error and no counts, a success the
            // reverse, and a job that never reached the engine has neither.
            let optional = |key: &str| params.get(key).and_then(Value::as_str).unwrap_or("");
            let run_id = optional("run_id");
            let error = optional("error");
            let summary = optional("summary");

            // Assembled as sections and joined rather than pushed: clippy's
            // `format_push_string` objects to `push_str(&format!(..))`, and a
            // section list also makes "which parts are conditional" readable.
            let mut sections = vec![format!("The {kind} job on {org} {state}.")];
            let mut facts = format!("job {job_id}");
            if !run_id.is_empty() {
                facts = format!("{facts}\nrun {run_id}");
            }
            sections.push(facts);
            if !summary.is_empty() {
                sections.push(format!("What it changed:\n{summary}"));
            }
            if !error.is_empty() {
                // Already chain-flattened by the dispatcher (`error_detail`),
                // so it reads as a sentence rather than the outermost
                // wrapper's Display.
                sections.push(format!("Why it failed:\n{error}"));
            }
            sections.push(
                "This report was sent because this workspace has run reporting configured. \
                 Ask an operator to remove ER_RUN_REPORT_TO to stop it."
                    .to_string(),
            );
            let body = format!("{}\n", sections.join("\n\n"));
            Ok(Rendered {
                subject: format!("{org}: {kind} {state}"),
                body,
            })
        }
        other => Err(MailError::Invalid(format!("unknown template {other:?}"))),
    }
}

/// Record run reports in the same transaction that settles their job.
///
/// # Errors
/// Propagates a Postgres lookup or outbox insert failure, rolling back settlement.
pub async fn record_run_report(
    client: &impl tokio_postgres::GenericClient,
    settled: &crate::Job,
    entity_counts: &[(String, i64)],
) -> Result<(), tokio_postgres::Error> {
    let Some(org) = er_entities::org::read::by_id(client, &settled.org_id)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(());
    };
    for message in
        crate::dispatcher::run_report_messages(&org.name, &org.env, settled, entity_counts)
    {
        er_entities::mail_delivery::create::enqueue(
            client,
            &er_ids::new_v7(),
            &settled.id,
            &settled.org_id,
            &message.to,
            &message.template,
            &serde_json::json!(message.params),
        )
        .await?;
    }
    Ok(())
}

/// Send due run reports, up to `budget`. Network delivery happens only after
/// the job and its durable outbox rows have committed.
///
/// # Errors
/// Propagates a Postgres claim or result-recording failure.
pub async fn drain(
    client: &tokio_postgres::Client,
    mailer: &Mailer,
    budget: usize,
) -> Result<usize, tokio_postgres::Error> {
    let mut attempted = 0;
    for _ in 0..budget {
        let Some(row) = er_entities::mail_delivery::update::claim(client)
            .await?
            .into_iter()
            .next()
        else {
            break;
        };
        attempted += 1;
        let Ok(params) = serde_json::from_value(row.params) else {
            er_entities::mail_delivery::update::settle(
                client,
                false,
                false,
                Some("stored template parameters are not an object"),
                &row.id,
            )
            .await?;
            continue;
        };
        let message = Message {
            to: row.recipient,
            template: row.template,
            params,
            org: None,
        };
        let (delivered, retryable, error) = match mailer.send(&message).await {
            Ok(()) => (true, false, None),
            Err(MailError::Invalid(error)) => (false, false, Some(error)),
            Err(MailError::NotConfigured) => {
                (false, true, Some("email is not configured".to_string()))
            }
            Err(MailError::Transport { .. }) => {
                (false, true, Some("mail transport failed".to_string()))
            }
        };
        er_entities::mail_delivery::update::settle(
            client,
            delivered,
            retryable,
            error.as_deref(),
            &row.id,
        )
        .await?;
    }
    Ok(attempted)
}

/// How this environment sends mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    /// Send through the SES API.
    Ses {
        /// The verified `From` address.
        from: String,
        /// An SES configuration set, for bounce and complaint tracking (§7.5).
        configuration_set: Option<String>,
        /// Mailbox that answers questions about account invitations and resets.
        account_reply_to: Option<String>,
    },
    /// Render and log instead of sending. The local and per-developer path:
    /// SES's sandbox only delivers to verified recipients, and a laptop stack
    /// has no AWS at all, so the link a flow depends on arrives in the server
    /// log. **Logs the body, which contains a single-use credential** — only
    /// ever for dev.
    Log,
    /// Email is not configured. Every send is [`MailError::NotConfigured`],
    /// which is the behaviour this repo had before the route existed.
    Off,
}

/// Decide the backend from a key lookup.
///
/// Takes a lookup rather than reading the environment directly so it is
/// testable: Rust 2024 makes `std::env::set_var` `unsafe`, and this workspace
/// denies `unsafe_code` — so a test that mutated the process environment could
/// not compile, and one that read it would depend on the runner's.
///
/// A misconfiguration degrades to [`Backend::Off`] with a warning rather than
/// failing the boot. Mail is best-effort by design (every caller has a
/// fallback), so refusing to start would turn a cosmetic misconfiguration into
/// an outage of the whole control plane.
fn backend_from(get: &dyn Fn(&str) -> Option<String>) -> Backend {
    let selected = get("ER_MAIL_BACKEND").unwrap_or_default();
    match selected.trim() {
        "log" => Backend::Log,
        "ses" => {
            let from = get("ER_MAIL_FROM")
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            let Some(from) = from else {
                tracing::warn!(
                    "ER_MAIL_BACKEND=ses but ER_MAIL_FROM is unset or empty; email is disabled"
                );
                return Backend::Off;
            };
            Backend::Ses {
                from,
                configuration_set: get("ER_MAIL_CONFIGURATION_SET")
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty()),
                account_reply_to: get("ER_MAIL_ACCOUNT_REPLY_TO")
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty()),
            }
        }
        other => {
            if !other.is_empty() && other != "off" {
                tracing::warn!(
                    backend = ?other,
                    "unrecognised ER_MAIL_BACKEND (expected ses, log or off); email is disabled"
                );
            }
            Backend::Off
        }
    }
}

/// The mailer: a backend plus, for SES, its client.
pub struct Mailer {
    backend: Backend,
    ses: Option<aws_sdk_sesv2::Client>,
}

impl std::fmt::Debug for Mailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailer")
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

impl Mailer {
    /// A mailer that refuses every send.
    #[must_use]
    pub fn off() -> Self {
        Self {
            backend: Backend::Off,
            ses: None,
        }
    }

    /// A mailer that renders to the log.
    #[must_use]
    pub fn logging() -> Self {
        Self {
            backend: Backend::Log,
            ses: None,
        }
    }

    /// Build from the environment.
    ///
    /// `ER_MAIL_BACKEND` selects `ses`, `log` or `off` (the default, and the
    /// value for any unrecognised setting — an environment that meant to send
    /// mail and typo'd the backend gets 503s and a warning, not a crash at
    /// boot). SES additionally needs `ER_MAIL_FROM`, and takes an optional
    /// `ER_MAIL_CONFIGURATION_SET` and `ER_MAIL_ACCOUNT_REPLY_TO`.
    ///
    /// Credentials come from the default provider chain, which in-cluster means
    /// the container-credentials provider that EKS Pod Identity populates. There
    /// is nothing to configure and no key to rotate.
    pub async fn from_env() -> Self {
        Self::with_backend(backend_from(&|key| std::env::var(key).ok())).await
    }

    /// Build a mailer for an already-decided backend, constructing the SES
    /// client only when one is needed.
    pub async fn with_backend(backend: Backend) -> Self {
        if !matches!(backend, Backend::Ses { .. }) {
            return Self { backend, ses: None };
        }
        let config = aws_mail_config().await;
        Self {
            backend,
            ses: Some(aws_sdk_sesv2::Client::new(&config)),
        }
    }

    /// Which backend this mailer uses.
    #[must_use]
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// Render and send. Rendering happens for every backend, including
    /// [`Backend::Off`] — a bad template is the caller's bug and should be
    /// reported as one in every environment, not hidden by whichever one has
    /// mail turned off.
    pub async fn send(&self, message: &Message) -> Result<(), MailError> {
        let rendered = render(message)?;
        match (&self.backend, &self.ses) {
            // `Ses` without a client is only constructible by hand —
            // `with_backend` always builds one for that variant — so it is
            // treated as unconfigured rather than panicking.
            (Backend::Off, _) | (Backend::Ses { .. }, None) => Err(MailError::NotConfigured),
            (Backend::Log, _) => {
                // DELIBERATE, and allowlisted in `structured_logging.rs`. The
                // `log` backend's whole purpose is that a developer reads the
                // rendered email in their terminal; the multi-line
                // subject-and-body layout IS the feature, and folding it into
                // JSON fields would defeat it. It also carries a recipient
                // address and a body, so it must stay on the stderr path —
                // which `SpansOnly` keeps out of the exported spans and Fluent
                // Bit ships in-account.
                eprintln!(
                    "er-server: [mail:log] to={} template={} org={}\n  subject: {}\n{}",
                    message.to,
                    message.template,
                    message.org.as_deref().unwrap_or("-"),
                    rendered.subject,
                    rendered.body
                );
                Ok(())
            }
            (
                Backend::Ses {
                    from,
                    configuration_set,
                    account_reply_to,
                },
                Some(client),
            ) => {
                let mut call = ses_request(
                    client,
                    from,
                    &message.to,
                    configuration_set.as_deref(),
                    &rendered,
                )?;
                if let Some(address) =
                    account_reply_address(&message.template, account_reply_to.as_deref())
                {
                    call = call.reply_to_addresses(address);
                }
                call.send().await.map_err(boxed)?;
                Ok(())
            }
        }
    }

    pub(crate) fn supports_contact(&self) -> bool {
        self.ses.is_some()
            && matches!(
                &self.backend,
                Backend::Ses {
                    configuration_set: Some(_),
                    ..
                }
            )
    }

    pub(crate) async fn send_contact(
        &self,
        to: &str,
        reply_to: &str,
        receipt: &str,
        attempt: i64,
        rendered: &Rendered,
    ) -> ContactSendOutcome {
        let (
            Backend::Ses {
                from,
                configuration_set: Some(set),
                ..
            },
            Some(client),
        ) = (&self.backend, &self.ses)
        else {
            return ContactSendOutcome::Retry("mail_unavailable");
        };
        let Ok(call) = ses_request(client, from, to, Some(set), rendered) else {
            return ContactSendOutcome::Failed("mail_content");
        };
        let submission_tag = aws_sdk_sesv2::types::MessageTag::builder()
            .name("contact_submission")
            .value(receipt)
            .build();
        let attempt_tag = aws_sdk_sesv2::types::MessageTag::builder()
            .name("contact_attempt")
            .value(attempt.to_string())
            .build();
        let (Ok(submission_tag), Ok(attempt_tag)) = (submission_tag, attempt_tag) else {
            return ContactSendOutcome::Failed("mail_tags");
        };

        let send = call
            .reply_to_addresses(reply_to)
            .email_tags(submission_tag)
            .email_tags(attempt_tag)
            .customize()
            .config_override(
                aws_sdk_sesv2::config::Builder::new()
                    .retry_config(aws_config::retry::RetryConfig::standard().with_max_attempts(1)),
            )
            .send();
        match tokio::time::timeout(std::time::Duration::from_secs(20), send).await {
            Ok(Ok(_)) => ContactSendOutcome::Submitted,
            Ok(Err(error)) => match error.as_service_error() {
                Some(service)
                    if service.is_too_many_requests_exception()
                        || service.is_limit_exceeded_exception() =>
                {
                    ContactSendOutcome::Retry("ses_throttled")
                }
                Some(service)
                    if service.is_message_rejected()
                        || service.is_bad_request_exception()
                        || service.is_mail_from_domain_not_verified_exception() =>
                {
                    ContactSendOutcome::Failed("ses_rejected")
                }
                _ => ContactSendOutcome::Uncertain,
            },
            Err(_) => ContactSendOutcome::Uncertain,
        }
    }
}

pub(crate) enum ContactSendOutcome {
    Submitted,
    Retry(&'static str),
    Failed(&'static str),
    Uncertain,
}

/// Explicit ring-backed HTTPS for SDKs using the pod's temporary credentials.
pub(crate) async fn aws_mail_config() -> aws_config::SdkConfig {
    let http = aws_smithy_http_client::Builder::new()
        .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
            aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
        ))
        .build_https();
    let loader = aws_config::defaults(aws_config::BehaviorVersion::latest()).http_client(http);
    // Keep the SDK configuration future on the heap: the SDK grew it past
    // Clippy's large-future threshold in the executor paths (#1746).
    Box::pin(loader.load()).await
}

fn ses_request(
    client: &aws_sdk_sesv2::Client,
    from: &str,
    to: &str,
    configuration_set: Option<&str>,
    rendered: &Rendered,
) -> Result<aws_sdk_sesv2::operation::send_email::builders::SendEmailFluentBuilder, MailError> {
    let body = aws_sdk_sesv2::types::Body::builder()
        .text(
            aws_sdk_sesv2::types::Content::builder()
                .data(&rendered.body)
                .charset("UTF-8")
                .build()
                .map_err(boxed)?,
        )
        .build();
    let message = aws_sdk_sesv2::types::Message::builder()
        .subject(
            aws_sdk_sesv2::types::Content::builder()
                .data(&rendered.subject)
                .charset("UTF-8")
                .build()
                .map_err(boxed)?,
        )
        .body(body)
        .build();
    let content = aws_sdk_sesv2::types::EmailContent::builder()
        .simple(message)
        .build();
    let destination = aws_sdk_sesv2::types::Destination::builder()
        .to_addresses(to)
        .build();
    let mut call = client
        .send_email()
        .from_email_address(from)
        .destination(destination)
        .content(content);
    if let Some(set) = configuration_set {
        call = call.configuration_set_name(set);
    }
    Ok(call)
}

fn account_reply_address<'a>(template: &str, address: Option<&'a str>) -> Option<&'a str> {
    match template {
        "invite" | "password_reset" => address,
        _ => None,
    }
}

fn boxed<E>(error: E) -> MailError
where
    E: std::error::Error + Send + Sync + 'static,
{
    MailError::Transport {
        source: Box::new(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(template: &str, params: &[(&str, &str)]) -> Message {
        Message {
            to: "person@example.com".to_string(),
            template: template.to_string(),
            params: params
                .iter()
                .map(|(k, v)| ((*k).to_string(), Value::String((*v).to_string())))
                .collect(),
            org: None,
        }
    }

    fn invite_params() -> Vec<(&'static str, &'static str)> {
        vec![
            ("org", "acme"),
            ("role", "steward"),
            ("invited_by", "admin@acme.com"),
            ("link", "https://app.example.com/invite/tok"),
        ]
    }

    #[test]
    fn every_template_the_bff_sends_renders() {
        // These three strings are the contract with relay.ts's callers. A
        // rename on either side must break this test.
        let invite = render(&message("invite", &invite_params())).expect("invite renders");
        assert!(invite.subject.contains("acme"));
        assert!(invite.body.contains("https://app.example.com/invite/tok"));
        assert!(invite.body.contains("steward"));
        assert!(invite.body.contains("admin@acme.com"));

        let reset = render(&message(
            "password_reset",
            &[("link", "https://app.example.com/reset/tok")],
        ))
        .expect("password_reset renders");
        assert!(reset.body.contains("https://app.example.com/reset/tok"));

        let signup = render(&message(
            "signup_verify",
            &[
                ("workspace", "acme"),
                ("link", "https://app.example.com/signup/verify/tok"),
            ],
        ))
        .expect("signup_verify renders");
        assert!(signup.subject.contains("acme"));
        assert!(
            signup
                .body
                .contains("https://app.example.com/signup/verify/tok")
        );
    }

    #[test]
    fn an_unknown_template_is_invalid_not_a_blank_message() {
        let error = render(&message("welcome_aboard", &[])).expect_err("must refuse");
        assert!(matches!(error, MailError::Invalid(_)));
        assert!(error.to_string().contains("welcome_aboard"));
    }

    #[test]
    fn a_missing_parameter_names_itself() {
        for omitted in ["org", "role", "invited_by", "link"] {
            let params: Vec<_> = invite_params()
                .into_iter()
                .filter(|(k, _)| *k != omitted)
                .collect();
            let error = render(&message("invite", &params)).unwrap_err().to_string();
            assert!(
                error.contains(omitted),
                "omitting {omitted:?} should name it, got: {error}"
            );
        }
    }

    #[test]
    fn a_blank_parameter_counts_as_missing() {
        // An empty `link` would render a message whose only purpose is the link.
        let params = vec![
            ("org", "acme"),
            ("role", "steward"),
            ("invited_by", "admin@acme.com"),
            ("link", "   "),
        ];
        assert!(render(&message("invite", &params)).is_err());
    }

    #[tokio::test]
    async fn the_off_backend_refuses_but_still_validates_the_template() {
        let mailer = Mailer::off();
        // A valid message is refused as unconfigured...
        let error = mailer
            .send(&message("invite", &invite_params()))
            .await
            .unwrap_err();
        assert!(matches!(error, MailError::NotConfigured));
        // ...but a bad template is still the caller's bug, in every environment.
        let error = mailer.send(&message("nope", &[])).await.unwrap_err();
        assert!(matches!(error, MailError::Invalid(_)));
    }

    #[tokio::test]
    async fn the_log_backend_accepts_a_renderable_message() {
        let mailer = Mailer::logging();
        assert!(
            mailer
                .send(&message("invite", &invite_params()))
                .await
                .is_ok()
        );
    }

    /// A lookup over a fixed table, standing in for the environment.
    fn envs(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |key| owned.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn an_unconfigured_or_misconfigured_environment_resolves_to_off() {
        // Nothing set at all — the default, and today's behaviour.
        assert_eq!(backend_from(&envs(&[])), Backend::Off);
        assert_eq!(
            backend_from(&envs(&[("ER_MAIL_BACKEND", "off")])),
            Backend::Off
        );
        // A typo'd backend degrades rather than failing the boot: mail is
        // best-effort and the control plane has other jobs.
        assert_eq!(
            backend_from(&envs(&[("ER_MAIL_BACKEND", "sendgrid")])),
            Backend::Off
        );
        // ses without a From address cannot send, so it must not look enabled.
        assert_eq!(
            backend_from(&envs(&[("ER_MAIL_BACKEND", "ses")])),
            Backend::Off
        );
        assert_eq!(
            backend_from(&envs(&[("ER_MAIL_BACKEND", "ses"), ("ER_MAIL_FROM", "  ")])),
            Backend::Off
        );
    }

    #[test]
    fn replies_to_account_mail_use_the_configured_inbox() {
        let address = Some("support@example.com");
        assert_eq!(account_reply_address("invite", address), address);
        assert_eq!(account_reply_address("password_reset", address), address);
        assert_eq!(account_reply_address("run_report", address), None);
        assert_eq!(account_reply_address("invite", None), None);
    }

    #[test]
    fn a_configured_environment_resolves_to_its_backend() {
        assert_eq!(
            backend_from(&envs(&[("ER_MAIL_BACKEND", "log")])),
            Backend::Log
        );
        assert_eq!(
            backend_from(&envs(&[
                ("ER_MAIL_BACKEND", "ses"),
                ("ER_MAIL_FROM", " no-reply@example.com "),
            ])),
            Backend::Ses {
                // Trimmed: a trailing space in a Secrets Manager value would
                // otherwise reach SES as part of the address.
                from: "no-reply@example.com".to_string(),
                configuration_set: None,
                account_reply_to: None,
            }
        );
        assert_eq!(
            backend_from(&envs(&[
                ("ER_MAIL_BACKEND", "ses"),
                ("ER_MAIL_FROM", "no-reply@example.com"),
                ("ER_MAIL_CONFIGURATION_SET", "er-dev"),
                ("ER_MAIL_ACCOUNT_REPLY_TO", " support@example.com "),
            ])),
            Backend::Ses {
                from: "no-reply@example.com".to_string(),
                configuration_set: Some("er-dev".to_string()),
                account_reply_to: Some("support@example.com".to_string()),
            }
        );
    }
}
