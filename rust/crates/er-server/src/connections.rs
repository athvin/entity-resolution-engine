//! Connections (#1604): one org-scoped object for every provider.
//!
//! A connection is a credential and an endpoint, plus the directions it may
//! carry data in, set up once and attached to any number of datasets. What is
//! shared lives here — the provider list, direction validation, the settings
//! each provider takes and the health check's outcome — and what a provider
//! adds stays at its boundary: Salesforce keeps its provider-detail table
//! (`salesforce_connections`, which a connection shares its id with) and its
//! OAuth client; S3 is non-secret settings plus a role this system assumes.
//!
//! Nothing in this module returns or logs a secret. The S3 path holds none
//! (role assumption with an external id), and the Salesforce check reports a
//! status and an error class, never the provider's raw body.

use serde_json::{Map, Value, json};

/// The directions a connection can carry data in.
pub const DIRECTIONS: [&str; 2] = ["ingress", "egress"];

/// A provider this system can connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    S3,
    Salesforce,
}

impl Provider {
    /// Parse a provider name, or say which ones exist.
    ///
    /// # Errors
    /// The name is not a provider this build supports.
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "s3" => Ok(Self::S3),
            "salesforce" => Ok(Self::Salesforce),
            other => Err(format!(
                "provider {other:?} is not supported; this system connects to s3 and salesforce"
            )),
        }
    }

    /// The stored and wire name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::S3 => "s3",
            Self::Salesforce => "salesforce",
        }
    }

    /// The directions this provider can carry. Both, for both providers today:
    /// S3 is read from (ingress) and delivered to (egress, #1607); Salesforce
    /// is extracted from and written back to.
    #[must_use]
    pub fn supported_directions(self) -> &'static [&'static str] {
        &DIRECTIONS
    }
}

/// Validate a requested direction list against the provider, defaulting to
/// everything the provider supports. Returns the canonical order.
///
/// # Errors
/// An empty list, an unknown or repeated direction, or one the provider
/// cannot carry.
pub fn directions(provider: Provider, requested: Option<&[String]>) -> Result<Vec<String>, String> {
    let supported = provider.supported_directions();
    let Some(requested) = requested else {
        return Ok(supported.iter().map(|d| (*d).to_string()).collect());
    };
    if requested.is_empty() {
        return Err("directions, when given, names at least one of ingress, egress".to_string());
    }
    for (i, d) in requested.iter().enumerate() {
        if !DIRECTIONS.contains(&d.as_str()) {
            return Err(format!(
                "unknown direction {d:?}; a connection carries ingress or egress"
            ));
        }
        if !supported.contains(&d.as_str()) {
            return Err(format!(
                "a {} connection cannot carry {d}",
                provider.as_str()
            ));
        }
        if requested[..i].contains(d) {
            return Err(format!("direction {d:?} is listed twice"));
        }
    }
    Ok(DIRECTIONS
        .iter()
        .filter(|d| requested.iter().any(|r| r == *d))
        .map(|d| (*d).to_string())
        .collect())
}

/// An S3 connection's settings, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Settings {
    pub bucket: String,
    pub prefix: String,
    pub region: String,
    pub role_arn: String,
    pub external_id: String,
    /// An operator-configured source moved onto a connection (#1606): read
    /// with this system's own identity, the way the operator columns always
    /// were, so it has no role to assume. Never settable through the API — a
    /// tenant pointing this system's identity at a bucket of their choosing
    /// is the confused deputy the external id exists to prevent.
    pub host_identity: bool,
}

impl S3Settings {
    /// The stored and wire form.
    #[must_use]
    pub fn to_json(&self) -> Value {
        if self.host_identity {
            return json!({
                "bucket": self.bucket,
                "prefix": self.prefix,
                "region": self.region,
                "identity": "host",
            });
        }
        json!({
            "bucket": self.bucket,
            "prefix": self.prefix,
            "region": self.region,
            "role_arn": self.role_arn,
            "external_id": self.external_id,
        })
    }

    /// `s3://bucket/prefix`, for messages.
    #[must_use]
    pub fn location(&self) -> String {
        format!("s3://{}/{}", self.bucket, self.prefix)
    }

    /// The regional endpoint the SDK will reach, for the outbound-URL guard.
    #[must_use]
    pub fn endpoint(&self) -> String {
        format!("https://s3.{}.amazonaws.com/", self.region)
    }
}

/// The variable naming the roles this deployment assumes a customer's role
/// from (#1662), as an `aws:PrincipalArn` pattern; the chart sets it.
pub const AWS_PRINCIPAL_ENV: &str = "ER_CONNECTION_PRINCIPAL_ARN_LIKE";

/// The AWS principal an S3 connection's role must trust (#1662).
///
/// Three processes assume a customer's role, each under its own Pod Identity
/// role: the API's connection test, the dispatcher's ingress poll and a
/// runner's result delivery. So the trust policy cannot name one role. It
/// names this deployment's account as the principal and narrows it, with an
/// `aws:PrincipalArn` condition, to this deployment's own roles. The
/// account's guard denies keep any other environment from minting a role
/// that matches. Which of those roles may actually call `sts:AssumeRole` is
/// this system's IAM, and every such grant also requires an external id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsPrincipal {
    /// `Principal.AWS`: `arn:<partition>:iam::<account>:root`.
    pub principal: String,
    /// The `aws:PrincipalArn` the trust policy accepts (`ArnLike`), e.g.
    /// `arn:aws:iam::123456789012:role/er-prod-*`.
    pub principal_arn_like: String,
}

impl AwsPrincipal {
    /// Read [`AWS_PRINCIPAL_ENV`]'s value. Unset or blank is `Ok(None)`: this
    /// deployment does not assume customer roles, and says so rather than
    /// guessing an account.
    ///
    /// # Errors
    /// The value is set but is not a role ARN pattern [`Self::parse`] accepts.
    pub fn from_env_value(value: Option<&str>) -> Result<Option<Self>, String> {
        match value.map(str::trim) {
            None | Some("") => Ok(None),
            Some(v) => Self::parse(v).map(Some),
        }
    }

    /// Parse a role ARN pattern, `arn:<partition>:iam::<account>:role/<name>`,
    /// where `<name>` may end in `*`. The account's root becomes the
    /// principal.
    ///
    /// # Errors
    /// Not an IAM role ARN, a wildcard anywhere but the end, or a pattern
    /// that matches every role in the account — a condition that narrows
    /// nothing is refused rather than published.
    pub fn parse(arn_like: &str) -> Result<Self, String> {
        let shape = || {
            format!(
                "{AWS_PRINCIPAL_ENV} {arn_like:?} is not a role ARN pattern like \
                 arn:aws:iam::123456789012:role/er-prod-*"
            )
        };
        let rest = arn_like.strip_prefix("arn:").ok_or_else(shape)?;
        let mut parts = rest.splitn(5, ':');
        let partition = parts.next().unwrap_or_default();
        let service = parts.next().unwrap_or_default();
        let region = parts.next().unwrap_or_default();
        let account = parts.next().unwrap_or_default();
        let resource = parts.next().unwrap_or_default();
        let name = resource.strip_prefix("role/").ok_or_else(shape)?;
        if !matches!(partition, "aws" | "aws-us-gov" | "aws-cn")
            || service != "iam"
            || !region.is_empty()
            || account.len() != 12
            || !account.chars().all(|c| c.is_ascii_digit())
            || name.is_empty()
            || name.len() > 512
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+=,.@_-/*".contains(c))
        {
            return Err(shape());
        }
        let stem = name.strip_suffix('*').unwrap_or(name);
        if stem.contains('*') {
            return Err(format!(
                "{AWS_PRINCIPAL_ENV} {arn_like:?} may only end in a wildcard"
            ));
        }
        if stem.is_empty() {
            return Err(format!(
                "{AWS_PRINCIPAL_ENV} {arn_like:?} matches every role in the account; name this deployment's roles"
            ));
        }
        Ok(Self {
            principal: format!("arn:{partition}:iam::{account}:root"),
            principal_arn_like: arn_like.to_string(),
        })
    }
}

/// A fresh external id: 24 random bytes, hex. This system generates it, as
/// AWS recommends for a third party assuming a customer's role — the customer
/// puts it in the role's trust policy, which is why it is shown, not hidden:
/// an external id guards against the confused deputy, it is not a secret.
#[must_use]
pub fn gen_external_id() -> String {
    use rand::Rng;
    let mut buf = [0u8; 24];
    rand::rng().fill_bytes(&mut buf);
    format!("er-{}", hex::encode(buf))
}

fn valid_bucket(b: &str) -> bool {
    (3..=63).contains(&b.len())
        && b.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && b.starts_with(|c: char| c.is_ascii_alphanumeric())
        && b.ends_with(|c: char| c.is_ascii_alphanumeric())
        && !b.contains("..")
}

/// `us-east-1`, `eu-central-2`, `us-gov-west-1`, `ap-southeast-4`. Checked
/// strictly because it is spliced into the endpoint host name: a region of
/// `x.attacker.example#` must not become a hostname.
fn valid_region(r: &str) -> bool {
    let parts: Vec<&str> = r.split('-').collect();
    parts.len() >= 3
        && parts.len() <= 4
        && parts[0].len() == 2
        && parts[0].chars().all(|c| c.is_ascii_lowercase())
        && parts[1..parts.len() - 1]
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase()))
        && parts
            .last()
            .is_some_and(|n| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()))
}

fn valid_role_arn(arn: &str) -> bool {
    let Some(rest) = arn.strip_prefix("arn:") else {
        return false;
    };
    let mut parts = rest.splitn(5, ':');
    let partition = parts.next().unwrap_or_default();
    let service = parts.next().unwrap_or_default();
    let region = parts.next().unwrap_or_default();
    let account = parts.next().unwrap_or_default();
    let resource = parts.next().unwrap_or_default();
    matches!(partition, "aws" | "aws-us-gov" | "aws-cn")
        && service == "iam"
        && region.is_empty()
        && account.len() == 12
        && account.chars().all(|c| c.is_ascii_digit())
        && resource.strip_prefix("role/").is_some_and(|name| {
            !name.is_empty()
                && name.len() <= 512
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+=,.@_-/".contains(c))
        })
}

fn valid_external_id(id: &str) -> bool {
    (2..=1224).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+=,.@:/_-".contains(c))
}

/// Why a request may not carry `settings.external_id` (#1767), in the words
/// the 422 uses: the field, that this system generates it, and what to do.
pub const EXTERNAL_ID_SUPPLIED: &str = "settings.external_id is generated by this system and \
     cannot be set or changed: an external id a caller can choose could be another \
     customer's, which is the confused deputy it exists to prevent. Omit it; the \
     connection keeps the one this system issued";

/// Where a parsed S3 connection's external id comes from.
enum ExternalId<'a> {
    /// A request: never from the body. A new connection gets a fresh one; a
    /// patch keeps `previous`, the id the customer's trust policy already names.
    Issued { previous: Option<&'a str> },
    /// A stored row: the id it holds, which this system issued unless a caller
    /// supplied it before #1767 ([`assume_refusal`] decides what that means).
    Stored,
}

/// Validate an S3 connection's settings from a request: a create (`previous`
/// is `None`, and a fresh external id is generated) or a patch (`previous` is
/// the stored id, which is kept). A body naming `external_id` is refused
/// either way, even with the value already held (#1767).
///
/// # Errors
/// The settings are not an object, carry `external_id` or an unknown key, or a
/// field fails its shape.
pub fn s3_settings(raw: &Value, previous_external_id: Option<&str>) -> Result<S3Settings, String> {
    parse_s3(
        raw,
        ExternalId::Issued {
            previous: previous_external_id,
        },
    )
}

fn parse_s3(raw: &Value, external: ExternalId<'_>) -> Result<S3Settings, String> {
    let Some(obj) = raw.as_object() else {
        return Err("settings must be an object".to_string());
    };
    let issued = matches!(external, ExternalId::Issued { .. });
    if issued && obj.contains_key("external_id") {
        return Err(EXTERNAL_ID_SUPPLIED.to_string());
    }
    let keys: &[&str] = if issued {
        &["bucket", "prefix", "region", "role_arn"]
    } else {
        &["bucket", "prefix", "region", "role_arn", "external_id"]
    };
    if let Some(unknown) = obj.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(format!(
            "unknown s3 setting {unknown:?}; s3 takes {}",
            keys.join(", ")
        ));
    }
    let text = |key: &str| -> Result<Option<String>, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
            Some(_) => Err(format!("settings.{key} must be a string")),
        }
    };
    let required = |key: &str| -> Result<String, String> {
        text(key)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("settings.{key} is required for an s3 connection"))
    };
    let bucket = required("bucket")?;
    if !valid_bucket(&bucket) {
        return Err(format!(
            "settings.bucket {bucket:?} is not an S3 bucket name"
        ));
    }
    let region = required("region")?;
    if !valid_region(&region) {
        return Err(format!(
            "settings.region {region:?} is not an AWS region like us-east-1"
        ));
    }
    let role_arn = required("role_arn")?;
    if !valid_role_arn(&role_arn) {
        return Err(format!(
            "settings.role_arn {role_arn:?} is not an IAM role ARN like \
             arn:aws:iam::123456789012:role/er-ingest"
        ));
    }
    let prefix = text("prefix")?.unwrap_or_default();
    if prefix.starts_with('/') || prefix.len() > 1024 || prefix.contains("..") {
        return Err(format!(
            "settings.prefix {prefix:?} must be a key prefix without a leading slash or '..'"
        ));
    }
    let external_id = match external {
        ExternalId::Issued { previous } => previous.map_or_else(gen_external_id, str::to_string),
        ExternalId::Stored => match text("external_id")?.filter(|s| !s.is_empty()) {
            Some(id) if valid_external_id(&id) => id,
            Some(id) => {
                return Err(format!(
                    "stored external_id {id:?} is not a valid external id (2-1224 of A-Z a-z 0-9 +=,.@:/_-)"
                ));
            }
            None => return Err("the stored settings carry no external_id".to_string()),
        },
    };
    Ok(S3Settings {
        bucket,
        prefix,
        region,
        role_arn,
        external_id,
        host_identity: false,
    })
}

/// Read a STORED S3 connection's settings: everything [`s3_settings`]
/// accepts plus the external id the row holds, and the operator-managed form
/// (`"identity": "host"`) that only this system writes. The API never parses
/// through here, so a tenant can claim neither the host identity nor an id.
/// Reading is not assuming: [`assume_refusal`] and [`s3_client`] decide that.
///
/// # Errors
/// The stored settings no longer validate.
pub fn s3_settings_stored(raw: &Value) -> Result<S3Settings, String> {
    if raw.get("identity").and_then(Value::as_str) != Some("host") {
        return parse_s3(raw, ExternalId::Stored);
    }
    let text = |key: &str| {
        raw.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let bucket = text("bucket");
    if !valid_bucket(&bucket) {
        return Err(format!("stored bucket {bucket:?} is not an S3 bucket name"));
    }
    let region = text("region");
    if !valid_region(&region) {
        return Err(format!("stored region {region:?} is not an AWS region"));
    }
    Ok(S3Settings {
        bucket,
        prefix: text("prefix"),
        region,
        role_arn: String::new(),
        external_id: String::new(),
        host_identity: true,
    })
}

/// Whether `id` has the shape [`gen_external_id`] mints: `er-` and 48
/// lowercase hex digits, 192 random bits.
#[must_use]
pub fn is_issued_external_id(id: &str) -> bool {
    id.len() == 51
        && id.starts_with("er-")
        && id[3..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The refusal a connection gets when another connection holds its external
/// id (#1767): only a caller could have put one id on two connections, and
/// one of them may be the role's rightful owner.
pub const EXTERNAL_ID_SHARED: &str = "refused: another connection holds this external id, so \
     it may be the one another customer's trust policy names. This system has not \
     assumed the role. Create a new connection for a fresh id, move this one's \
     bindings to it, then delete this one";

/// Why this system will not assume a customer's role with `settings`, or
/// `None` when it may (#1767). Pure, so it runs at the one chokepoint,
/// [`s3_client`], and wherever a caller wants to refuse before anything
/// else: an id this system did not generate is one a caller chose, and a
/// chosen id may be another customer's. Uniqueness, the other half, needs the
/// database: [`EXTERNAL_ID_SHARED`].
#[must_use]
pub fn assume_refusal(settings: &S3Settings) -> Option<String> {
    if settings.host_identity || is_issued_external_id(&settings.external_id) {
        return None;
    }
    Some(
        "refused: this connection's external id is not one this system generated: a \
         caller supplied it before that was refused (#1767), and an id a caller \
         chooses may be another customer's. This system has not assumed the role. \
         Create a new connection for a fresh id, move this one's bindings to it, then \
         delete this one"
            .to_string(),
    )
}

/// An S3 client for `settings`: this system's own identity for an
/// operator-managed connection, otherwise the customer's role assumed with
/// the connection's external id. The ring-backed HTTPS client is the one
/// every SDK client here uses (mail.rs gives the reason).
///
/// # Errors
/// [`assume_refusal`]: the external id is not one this system generated. No
/// role is assumed and no credential is resolved.
pub async fn s3_client(settings: &S3Settings, session: &str) -> Result<aws_sdk_s3::Client, String> {
    if let Some(refusal) = assume_refusal(settings) {
        return Err(refusal);
    }
    let https = aws_smithy_http_client::Builder::new()
        .tls_provider(aws_smithy_http_client::tls::Provider::Rustls(
            aws_smithy_http_client::tls::rustls_provider::CryptoMode::Ring,
        ))
        .build_https();
    let region = aws_config::Region::new(settings.region.clone());
    let base = aws_config::defaults(aws_config::BehaviorVersion::latest())
        .http_client(https)
        .region(region.clone())
        .load()
        .await;
    if settings.host_identity {
        return Ok(aws_sdk_s3::Client::new(&base));
    }
    let role = aws_config::sts::AssumeRoleProvider::builder(&settings.role_arn)
        .external_id(&settings.external_id)
        .session_name(session)
        .region(region)
        .configure(&base)
        .build()
        .await;
    Ok(aws_sdk_s3::Client::from_conf(
        aws_sdk_s3::config::Builder::from(&base)
            .credentials_provider(role)
            .build(),
    ))
}

/// A Salesforce connection's wire settings, built from its provider-detail
/// row — never stored twice, so the detail row stays the one source.
#[must_use]
pub fn salesforce_settings(instance_url: &str, auth_kind: &str, api_version: &str) -> Value {
    let mut m = Map::new();
    m.insert("instance_url".into(), json!(instance_url));
    m.insert("auth_kind".into(), json!(auth_kind));
    m.insert("api_version".into(), json!(api_version));
    Value::Object(m)
}

/// What a connection test found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    pub ok: bool,
    /// A sentence about the outcome: status codes and error classes, never a
    /// credential or a raw provider body.
    pub detail: String,
}

impl CheckOutcome {
    fn ok(detail: impl Into<String>) -> Self {
        Self {
            ok: true,
            detail: detail.into(),
        }
    }

    fn failed(detail: impl Into<String>) -> Self {
        Self {
            ok: false,
            detail: detail.into(),
        }
    }
}

/// Keep a provider-supplied message to a bounded, single-line excerpt, and
/// make sure it cannot carry `secret` back to the caller even if a provider
/// were to echo it.
fn scrub(message: &str, secrets: &[&str]) -> String {
    let mut line: String = message
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect();
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        line = line.replace(secret, "[redacted]");
    }
    line
}

/// Test an S3 connection: the external id is one this system generated
/// ([`assume_refusal`], before anything leaves the process), the endpoint
/// passes the outbound-URL guard, this system assumes the customer's role
/// with the external id, and lists one page of the prefix. The caller checks
/// the id's uniqueness first, which needs the database.
pub async fn check_s3(settings: &S3Settings) -> CheckOutcome {
    if let Some(refusal) = assume_refusal(settings) {
        return CheckOutcome::failed(refusal);
    }
    if let Err(rejection) =
        crate::urlguard::check(&settings.endpoint(), crate::urlguard::Egress::Guarded).await
    {
        return CheckOutcome::failed(format!("refused: {rejection}"));
    }
    let client = match s3_client(settings, "er-connection-test").await {
        Ok(client) => client,
        Err(refusal) => return CheckOutcome::failed(refusal),
    };
    match client
        .list_objects_v2()
        .bucket(&settings.bucket)
        .prefix(&settings.prefix)
        .max_keys(1)
        .send()
        .await
    {
        Ok(page) => CheckOutcome::ok(format!(
            "{} and listed {} ({} object(s) on the first page)",
            if settings.host_identity {
                "used this system's own identity".to_string()
            } else {
                format!("assumed {}", settings.role_arn)
            },
            settings.location(),
            page.key_count().unwrap_or_default()
        )),
        Err(e) => {
            let text = aws_sdk_s3::error::DisplayErrorContext(&e).to_string();
            CheckOutcome::failed(format!(
                "could not list {} as {}: {}",
                settings.location(),
                if settings.host_identity {
                    "this system"
                } else {
                    settings.role_arn.as_str()
                },
                scrub(&text, &[])
            ))
        }
    }
}

/// Test a Salesforce connection: the instance URL passes the outbound-URL
/// guard, and the client-credentials pair is exchanged for a token. The token
/// itself is discarded.
pub async fn check_salesforce(conn: crate::salesforce::Connection) -> CheckOutcome {
    if let Err(rejection) =
        crate::urlguard::check(&conn.instance_url, crate::urlguard::Egress::Guarded).await
    {
        return CheckOutcome::failed(format!("refused: {rejection}"));
    }
    let secrets = [conn.client_secret.clone(), conn.client_id.clone()];
    let instance = conn.instance_url.clone();
    // The Salesforce client is blocking. The span-carrying hop keeps the
    // token request's spans under this request's trace.
    match er_obs::spawn_blocking_in_span(move || crate::salesforce::check_token(&conn)).await {
        Ok(Ok(())) => CheckOutcome::ok(format!(
            "obtained a client-credentials token from {instance}"
        )),
        Ok(Err(e)) => {
            let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
            CheckOutcome::failed(scrub(&e.to_string(), &refs))
        }
        Err(_) => CheckOutcome::failed("the check did not complete"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s3(v: Value) -> Result<S3Settings, String> {
        s3_settings(&v, None)
    }

    #[test]
    fn directions_default_to_what_the_provider_carries_and_refuse_the_rest() {
        assert_eq!(
            directions(Provider::S3, None).unwrap(),
            vec!["ingress", "egress"]
        );
        assert_eq!(
            directions(
                Provider::Salesforce,
                Some(&["egress".into(), "ingress".into()])
            )
            .unwrap(),
            vec!["ingress", "egress"],
            "canonical order"
        );
        assert!(directions(Provider::S3, Some(&[])).is_err());
        assert!(directions(Provider::S3, Some(&["sideways".into()])).is_err());
        assert!(directions(Provider::S3, Some(&["ingress".into(), "ingress".into()])).is_err());
    }

    #[test]
    fn providers_parse_and_unknown_ones_name_the_list() {
        assert_eq!(Provider::parse("s3").unwrap(), Provider::S3);
        assert_eq!(Provider::parse("salesforce").unwrap(), Provider::Salesforce);
        assert!(
            Provider::parse("sftp")
                .unwrap_err()
                .contains("s3 and salesforce")
        );
    }

    #[test]
    fn s3_settings_validate_and_generate_the_external_id() {
        let ok = s3(json!({
            "bucket": "acme-drops",
            "prefix": "crm/",
            "region": "us-east-1",
            "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
        }))
        .unwrap();
        assert!(ok.external_id.starts_with("er-") && ok.external_id.len() == 51);
        assert!(is_issued_external_id(&ok.external_id));
        assert_eq!(ok.location(), "s3://acme-drops/crm/");
        assert_eq!(ok.endpoint(), "https://s3.us-east-1.amazonaws.com/");
        // The stored form reads back with the id it holds...
        let stored = s3_settings_stored(&ok.to_json()).unwrap();
        assert_eq!(stored, ok);
        // ...and a patch body (which never carries the id) keeps the stored one.
        let mut patch = ok.to_json();
        patch.as_object_mut().unwrap().remove("external_id");
        assert_eq!(
            s3_settings(&patch, Some("er-kept")).unwrap().external_id,
            "er-kept"
        );
        assert!(
            s3(json!({
                "bucket": "b-ok", "region": "us-gov-west-1",
                "role_arn": "arn:aws-us-gov:iam::123456789012:role/path/r",
            }))
            .is_ok()
        );
    }

    #[test]
    fn s3_settings_refuse_what_could_steer_the_endpoint_or_smuggle_keys() {
        let base = || {
            json!({
                "bucket": "acme-drops",
                "region": "us-east-1",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            })
        };
        for (key, value, expect) in [
            ("region", "x.attacker.example#", "region"),
            ("region", "us-east-1.evil", "region"),
            ("bucket", "Acme_Drops", "bucket"),
            ("bucket", "a..b", "bucket"),
            ("role_arn", "arn:aws:iam::12345:role/x", "role_arn"),
            ("role_arn", "arn:aws:s3:::bucket", "role_arn"),
            ("prefix", "/abs", "prefix"),
            ("prefix", "a/../b", "prefix"),
            ("external_id", "has space", "external_id"),
        ] {
            let mut v = base();
            v[key] = json!(value);
            let err = s3(v).unwrap_err();
            assert!(err.contains(expect), "{key}={value:?} → {err}");
        }
        let mut v = base();
        v["access_key_id"] = json!("AKIA...");
        assert!(s3(v).unwrap_err().contains("unknown s3 setting"));
        assert!(s3(json!("s3://x")).is_err());
        let mut v = base();
        v.as_object_mut().unwrap().remove("role_arn");
        assert!(s3(v).unwrap_err().contains("required"));
    }

    #[test]
    fn the_aws_principal_is_the_account_narrowed_to_its_own_roles() {
        let p = AwsPrincipal::parse("arn:aws:iam::123456789012:role/er-prod-*").unwrap();
        assert_eq!(p.principal, "arn:aws:iam::123456789012:root");
        assert_eq!(
            p.principal_arn_like,
            "arn:aws:iam::123456789012:role/er-prod-*"
        );
        // An exact role is a pattern too, and the partition carries over.
        let gov = AwsPrincipal::parse("arn:aws-us-gov:iam::123456789012:role/er-api").unwrap();
        assert_eq!(gov.principal, "arn:aws-us-gov:iam::123456789012:root");
        // Unset or blank is "not configured", never a guess.
        assert_eq!(AwsPrincipal::from_env_value(None), Ok(None));
        assert_eq!(AwsPrincipal::from_env_value(Some("  ")), Ok(None));
        assert!(
            AwsPrincipal::from_env_value(Some(" arn:aws:iam::123456789012:role/er-dev-* "))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn an_aws_principal_that_narrows_nothing_or_is_not_a_role_is_refused() {
        for (value, expect) in [
            ("arn:aws:iam::123456789012:role/*", "every role"),
            (
                "arn:aws:iam::123456789012:role/er-*-api",
                "only end in a wildcard",
            ),
            ("arn:aws:iam::123456789012:root", "not a role ARN pattern"),
            (
                "arn:aws:iam::12345:role/er-prod-*",
                "not a role ARN pattern",
            ),
            ("arn:aws:s3:::er-prod-*", "not a role ARN pattern"),
            (
                "arn:aws:iam:us-east-1:123456789012:role/x",
                "not a role ARN pattern",
            ),
            (
                "arn:aws:iam::123456789012:role/er prod",
                "not a role ARN pattern",
            ),
            ("er-prod-*", "not a role ARN pattern"),
        ] {
            let err = AwsPrincipal::parse(value).unwrap_err();
            assert!(err.contains(expect), "{value:?} → {err}");
            assert!(err.contains(AWS_PRINCIPAL_ENV), "names the variable: {err}");
        }
    }

    /// #1767: the confused deputy. A caller that chooses the external id can
    /// choose another tenant's, so no request may carry one — not on create,
    /// and not on a patch, even naming the value already held.
    #[test]
    fn a_caller_supplied_external_id_is_refused_on_create_and_on_patch() {
        let body = json!({
            "bucket": "acme-drops",
            "region": "us-east-1",
            "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            "external_id": "er-0123456789abcdef0123456789abcdef0123456789abcdef",
        });
        for previous in [
            None,
            Some("er-0123456789abcdef0123456789abcdef0123456789abcdef"),
        ] {
            let err = s3_settings(&body, previous).unwrap_err();
            assert!(
                err.contains("settings.external_id") && err.contains("generated by this system"),
                "previous={previous:?} → {err}"
            );
        }
    }

    /// #1767: a role is assumed only with an id this system generated. An
    /// id a caller supplied before that was refused reads back (the row still
    /// lists), but every way into an assumption refuses it, and does so before
    /// a credential is resolved.
    #[tokio::test]
    async fn only_an_external_id_this_system_generated_is_assumed_with() {
        let issued = gen_external_id();
        assert!(is_issued_external_id(&issued));
        for chosen in [
            "acme-prod",
            "er-0123456789abcdef0123456789abcdef0123456789abcde",
            "er-0123456789ABCDEF0123456789abcdef0123456789abcdef",
            "xx-0123456789abcdef0123456789abcdef0123456789abcdef",
            "er-0123456789abcdef0123456789abcdef0123456789abcdeg",
        ] {
            assert!(!is_issued_external_id(chosen), "{chosen}");
            let stored = s3_settings_stored(&json!({
                "bucket": "acme-drops",
                "region": "us-east-1",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
                "external_id": chosen,
            }))
            .expect("a pre-#1767 row still reads back");
            let refusal = assume_refusal(&stored).expect("never assumed with");
            assert!(
                refusal.contains("not one this system generated"),
                "{refusal}"
            );
            let err = s3_client(&stored, "er-test").await.unwrap_err();
            assert_eq!(err, refusal, "the chokepoint refuses it too");
            let outcome = check_s3(&stored).await;
            assert!(!outcome.ok && outcome.detail == refusal, "{outcome:?}");
        }
        let mut good = s3_settings_stored(&json!({
            "bucket": "acme-drops",
            "region": "us-east-1",
            "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            "external_id": issued,
        }))
        .unwrap();
        assert_eq!(assume_refusal(&good), None);
        // This system's own identity has no external id and needs none.
        good.host_identity = true;
        good.external_id = String::new();
        assert_eq!(assume_refusal(&good), None);
        // A stored row with no id is broken, not a reason to mint one.
        assert!(
            s3_settings_stored(&json!({
                "bucket": "acme-drops",
                "region": "us-east-1",
                "role_arn": "arn:aws:iam::123456789012:role/er-ingest",
            }))
            .unwrap_err()
            .contains("no external_id")
        );
    }

    #[test]
    fn a_scrubbed_message_is_one_bounded_line_without_the_secret() {
        let long = format!("first {} line\nsecond", "x".repeat(500));
        assert_eq!(scrub(&long, &[]).chars().count(), 300);
        assert_eq!(
            scrub("invalid_client: SEKRIT was rejected", &["SEKRIT", ""]),
            "invalid_client: [redacted] was rejected"
        );
    }
}
