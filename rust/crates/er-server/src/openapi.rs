//! The control-lane OpenAPI document. It references the generated public wire structs'
//! `utoipa::ToSchema` directly, so `openapi.json` — and the frontend's
//! `schema.d.ts`, regenerated from it — follow the entities with no hand-written
//! duplicate. The old document and `scripts/gen-api-types.mjs` were emitted from a
//! since-deleted Python FastAPI app; this is the Rust-owned replacement.
//!
//! The component schemas are the contract this pins; a Rust snapshot test holds
//! `openapi.json` byte-stable and `openapi-typescript` pins `schema.d.ts` from it.
//! Operations are derived from the router, handler signatures and response
//! constructors through `er-api-spec`, with no parallel route annotation table.

use utoipa::OpenApi;

mod compatibility;

/// Consumers of the generated contract. TypeScript continues to use Internal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Audience {
    Internal,
    Public,
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "er-server",
        version = "1.0.0",
        description = "Entity Resolution control + read API. Component schemas are generated from the entity definitions (entities/*/entity.yaml) via er-entity-gen; this document is their single serialized form.",
    ),
    components(schemas(
        er_entities::candidate_key::CandidateKeyWire,
        er_entities::column_profile::ColumnProfileWire,
        er_entities::entity_link::EntityLinkWire,
        er_entities::ingest_batch::IngestBatchWire,
        er_entities::matching_model::MatchingModelWire,
        er_entities::metric_snapshot::MetricSnapshotWire,
        er_entities::metric_snapshot_source::MetricSnapshotSourceWire,
        er_entities::pair_label::PairLabelWire,
        er_entities::profile_finding::ProfileFindingWire,
        er_entities::profile_run::ProfileRunWire,
        er_entities::record_quality::RecordQualityWire,
        er_entities::s3_ingest_cursor::S3IngestCursorWire,
        er_entities::tag::TagWire,
        er_entities::tagging::TaggingWire,
        er_entities::webhook_delivery::WebhookDeliveryWire,
        er_entities::golden_record::GoldenRecordWire,
        er_entities::golden_lineage::GoldenLineageWire,
        er_entities::acct_golden_record::AcctGoldenRecordWire,
        er_entities::acct_golden_lineage::AcctGoldenLineageWire,
        er_entities::job::JobWire,
        er_entities::org::OrgWire,
        er_entities::dataset::DatasetWire,
        er_entities::api_key::ApiKeyWire,
        er_entities::config_version::ConfigVersionWire,
        er_entities::schedule::ScheduleWire,
        er_entities::webhook::WebhookWire,
        er_entities::staged_steward_action::StagedStewardActionWire,
        er_entities::audit_log::AuditLogWire,
        er_entities::task_instance::TaskInstanceWire,
    ))
)]
pub struct ApiDoc;

/// Response envelopes that are not entities: the local structs handlers return
/// (`JobList`, …), each a `Serialize + ToSchema` beside its handler in `lib.rs`.
/// Kept apart from [`ApiDoc`], whose registrations the catalog guards hold to
/// exactly the `wire: [json]` entities; merged into the document at emission.
#[derive(OpenApi)]
#[openapi(components(schemas(
    crate::JobList,
    crate::TaskList,
    crate::ResumeAccepted,
    crate::ClearAccepted,
    crate::OrgProvisioned,
    crate::OrgAlreadyProvisioned,
    crate::OrgCreated,
    crate::OrgItem,
    crate::OrgView,
    crate::OrgResources,
    crate::DatasetView,
    crate::DatasetProvisioning,
    crate::DatasetCreated,
    crate::read::ReviewItem,
    crate::ReviewPage,
    crate::ReviewMergeGroup,
    crate::read::MergePlan,
    crate::MergePlanList,
    crate::read::UncertainPair,
    crate::LabelBand,
    crate::LabelOrigins,
    crate::LabelCoverage,
    crate::LabelingQueue,
    crate::LabelList,
    crate::Staged,
    crate::StagedApplied,
    crate::StagedBatch,
    crate::StagedBatchApplied,
    crate::EnrichOut,
    crate::EnrichSuggestionOut,
    crate::UnmergeStaged,
    crate::UnmergeApplied,
    crate::read::GoldenDetail,
    crate::read::GoldenRow,
    crate::web_merge::MergePreview,
    crate::UnmergePreview,
    crate::read::PersonGolden,
    crate::read::AccountGolden,
    crate::read::LineageItem,
    crate::read::EntityMember,
    crate::read::EntityEventItem,
    crate::RecordsByKey,
    crate::StagedRecords,
    crate::StagedRecordsApplied,
    crate::UnmatchStaged,
    crate::UnmatchApplied,
    crate::DeliveryAccepted,
    crate::UploadSession,
    crate::WritebackAuthorizationStarted,
    crate::MergesApplying,
    crate::BatchDecisionOut,
    crate::UpsertPolicyView,
    crate::LeadConversionView,
    crate::LeadConversionPage,
    crate::UpsertPolicyList,
    crate::UpsertPreviewView,
    crate::UpsertPreviewPage,
    crate::MergeApplyView,
    crate::BatchDecisionResult,
    crate::AutoApprovalView,
    crate::AutoApprovalList,
    crate::MergeRestoreView,
    crate::MergeRestoreStepView,
    crate::WritebackAuthorizationView,
    crate::WritebackPolicyView,
    crate::WritebackPolicyList,
    crate::MergePreviewSummary,
    crate::MergePreviewPage,
    crate::MergePreviewEvent,
    crate::MergePreviewDetail,
    crate::PreviewsGenerating,
    crate::OrgUsage,
    crate::DatasetUsage,
    crate::AllowanceSet,
    crate::UploadPart,
    crate::UploadAborted,
    crate::EntityLinkList,
    crate::EntityLinkDeleted,
    crate::ConfigVersionView,
    crate::ConfigVersionItem,
    crate::ConfigDraftCreated,
    crate::SourceColumnMapping,
    crate::SourceDraftIn,
    crate::SourceActivationReceipt,
    crate::ConfiguredSource,
    crate::ConfiguredSources,
    crate::ConfigValidation,
    crate::SourceFinding,
    crate::SourceMappingProposal,
    crate::SurvivorshipPreview,
    crate::SurvivorshipPreviewEntity,
    crate::SurvivorshipPreviewField,
    crate::ConfigPublished,
    crate::ConfigExplainOut,
    crate::ConfigProposalOut,
    crate::TransformPreview,
    crate::TransformPreviewValue,
    crate::TransformPreviewColumn,
    crate::LexiconPair,
    crate::Lexicon,
    crate::LexiconSaved,
    crate::KeyIssued,
    crate::KeyRevoked,
    crate::Deleted,
    crate::ScheduleItem,
    crate::ScheduleCreated,
    crate::ScheduleToggled,
    crate::WebhookItem,
    crate::WebhookCreated,
    crate::WebhookDeliveryList,
    crate::WebhookEventItem,
    crate::WebhookEventCatalog,
    crate::TagList,
    crate::TagSubjects,
    crate::TaggingList,
    crate::TagApplied,
    crate::TagRemoved,
    crate::TagRetired,
    crate::StagedCount,
    crate::read::RunItem,
    crate::read::RunEventItem,
    crate::RunEventPage,
    crate::read::Metrics,
    crate::read::Completeness,
    crate::read::DataQuality,
    crate::read::InsightPoint,
    crate::InsightSeries,
    crate::read::SourceInsight,
    crate::SourceInsights,
    crate::read::QualityBuckets,
    crate::read::QualityDimensions,
    crate::read::WorstRecord,
    crate::read::QualityReport,
    crate::read::QualityUnconfigured,
    crate::read::Quality,
    crate::ContradictionItem,
    crate::ContradictionList,
    er_cli::ResolveResult,
    er_cli::ResolveCandidate,
    er_cli::BlockingEstimate,
    er_cli::BlockingRuleEstimate,
    er_cli::LargestBlockEstimate,
    crate::MatchPreviewView,
    crate::PreviewPairView,
    crate::ModelSummary,
    crate::ModelCompiled,
    crate::ModelDetail,
    crate::ConfusionMetrics,
    crate::CurvePoint,
    crate::EvaluationCounts,
    crate::LabelEvaluation,
    crate::ModelEvaluation,
    crate::pg::AuditEntry,
    crate::SalesforceConnectionItem,
    crate::ConnectionItem,
    crate::ConnectionTested,
    crate::AwsPrincipalItem,
    crate::BindingItem,
    crate::LastDelivery,
    crate::DeliveryFailureSummary,
    crate::DeliveryItem,
    crate::DeliveryQueued,
    crate::read::ImportReceipt,
    crate::EmailAccepted,
    crate::read::ProfileFinding,
    crate::read::CandidateKeyItem,
    crate::read::ProfileReport,
    crate::read::ProfileNotYet,
    crate::read::Profile,
    crate::WorkOrder,
    crate::AttemptRetried,
    crate::ApiKeyList,
    crate::PersonDuplicatesPage,
    crate::AccountDuplicatesPage,
    crate::read::PersonDuplicateGroup,
    crate::read::AccountDuplicateGroup,
    crate::MatchScoresPage,
    crate::read::ScoredPair,
)))]
pub struct ResponseDoc;

/// Where customers call the API (#1527, #1563): `api.dupezero.com`, served by
/// the web app's `/v1` door and forwarded to this server. Only the PUBLIC
/// document names it; the internal one describes the in-cluster service, whose
/// address is the caller's own configuration.
pub const PUBLIC_API_SERVER: &str = "https://api.dupezero.com";

/// The OpenAPI document as pretty-printed JSON — the exact bytes committed to
/// `frontend/src/lib/api/openapi.json` and pinned by the snapshot test.
#[must_use]
pub fn openapi_json(audience: Audience) -> String {
    let mut doc = ApiDoc::openapi();
    doc.merge(ResponseDoc::openapi());
    add_operations(&mut doc, audience);
    if audience == Audience::Public {
        doc.servers = Some(vec![
            utoipa::openapi::server::ServerBuilder::new()
                .url(PUBLIC_API_SERVER)
                .description(Some("Production"))
                .build(),
        ]);
    }
    let mut json = doc
        .to_pretty_json()
        .expect("serialize the OpenAPI document");
    json.push('\n');
    json
}

fn add_operations(doc: &mut utoipa::openapi::OpenApi, audience: Audience) {
    use utoipa::openapi::{
        Required,
        path::{
            HttpMethod, OperationBuilder, ParameterBuilder, ParameterIn, PathItem, PathsBuilder,
        },
        request_body::RequestBodyBuilder,
        security::{HttpAuthScheme, HttpBuilder, SecurityRequirement, SecurityScheme},
    };
    let components = doc.components.as_mut().expect("registered entity schemas");
    components.add_security_scheme("bearerAuth", SecurityScheme::Http(
        HttpBuilder::new().scheme(HttpAuthScheme::Bearer)
            .description(Some("Tenant API key erk_{key_id}_{secret}, scoped to its organization and role. Operator operations require the separately configured operator bearer token; tenant keys cannot grant operator access. Roles form viewer < steward < admin < operator."))
            .build(),
    ));
    if audience == Audience::Internal {
        components.add_security_scheme("attemptAuth", SecurityScheme::Http(
            HttpBuilder::new().scheme(HttpAuthScheme::Bearer)
                .description(Some("Attempt-bound projected Kubernetes ServiceAccount token, or per-attempt fallback bearer token. Tenant API keys and the operator token do not authenticate this channel."))
                .build(),
        ));
    }
    let schemas = components.schemas.keys().cloned().collect();
    let operations = er_api_spec::operations(
        include_str!("lib.rs"),
        &[
            ("mail", include_str!("mail.rs")),
            ("remote_attempts", include_str!("remote_attempts.rs")),
            ("web_merge", include_str!("web_merge.rs")),
            ("web_unmerge", include_str!("web_unmerge.rs")),
        ],
        &schemas,
    )
    .unwrap_or_else(|e| panic!("derive OpenAPI operations: {e}"));
    // One shared response per error status (#1333), referenced by every
    // operation that can answer it, so the contract states each once.
    {
        use utoipa::openapi::response::ResponseBuilder;
        let statuses: std::collections::BTreeSet<u16> = operations
            .iter()
            .flat_map(|o| o.surface.statuses.iter().copied())
            .collect();
        let components = doc.components.as_mut().expect("registered entity schemas");
        for status in statuses {
            components.responses.insert(
                format!("Error{status}"),
                utoipa::openapi::RefOr::T(
                    ResponseBuilder::new()
                        .description(er_api_spec::status_reason(status))
                        .content(
                            "application/json",
                            json_content(serde_json::json!({
                                "type": "object",
                                "properties": {"detail": {"type": "string"}},
                                "required": ["detail"],
                            })),
                        )
                        .build(),
                ),
            );
        }
    }
    let mut paths = PathsBuilder::new();
    for derived in operations {
        if audience == Audience::Public
            && !er_api_spec::is_public_operation(&derived.path, &derived.role)
        {
            continue;
        }
        let mut operation = OperationBuilder::new()
            .operation_id(Some(&derived.name))
            .summary(Some(&derived.summary))
            .securities(Some(if derived.role == "public" {
                vec![]
            } else if derived.role == "attempt" {
                vec![SecurityRequirement::new(
                    "attemptAuth",
                    Vec::<String>::new(),
                )]
            } else {
                // OpenAPI 3.1 permits role names for non-OAuth security schemes.
                vec![SecurityRequirement::new("bearerAuth", [&derived.role])]
            }))
            .responses(operation_responses(
                &derived.responses,
                &derived.response_schemas,
                arrow_rows(&derived.method, &derived.path),
                &derived.surface,
                &derived.path,
            ));
        for header in &derived.surface.request_headers {
            operation = operation.parameter(
                ParameterBuilder::new()
                    .name(*header)
                    .parameter_in(ParameterIn::Header)
                    .required(
                        if derived.surface.required_request_headers.contains(header) {
                            Required::True
                        } else {
                            Required::False
                        },
                    )
                    .description(Some(if derived.surface.required_request_headers.contains(header) {
                        "Required retry key scoped to this actor and dataset. Retrying the same review and CSV returns the original activation and jobs. A changed request returns 409. Use 1–255 visible ASCII characters.".to_owned()
                    } else {
                        header_doc(header, &derived.path)
                    }))
                    .schema(Some(json_schema(
                        serde_json::json!({"type": "string", "maxLength": 255}),
                    )))
                    .build(),
            );
        }
        for param in derived.params {
            operation = operation.parameter(
                ParameterBuilder::new()
                    .name(param.name)
                    .parameter_in(if param.location == "query" {
                        ParameterIn::Query
                    } else {
                        ParameterIn::Path
                    })
                    .required(if param.required {
                        Required::True
                    } else {
                        Required::False
                    })
                    .description(param.description)
                    .schema(Some(json_schema(param.schema)))
                    .build(),
            );
        }
        if let Some(request) = derived.request {
            operation = operation.request_body(Some(
                RequestBodyBuilder::new()
                    .required(Some(if request.required {
                        Required::True
                    } else {
                        Required::False
                    }))
                    .content(request.media_type, json_content(request.schema))
                    .build(),
            ));
        }
        let method = match derived.method.as_str() {
            "GET" => HttpMethod::Get,
            "POST" => HttpMethod::Post,
            "PUT" => HttpMethod::Put,
            "PATCH" => HttpMethod::Patch,
            "DELETE" => HttpMethod::Delete,
            other => panic!("unsupported derived method {other}"),
        };
        paths = paths.path(derived.path, PathItem::new(method, operation.build()));
    }
    doc.paths = paths.build();
}

fn json_schema(mut value: serde_json::Value) -> utoipa::openapi::RefOr<utoipa::openapi::Schema> {
    prepare_utoipa_schema(&mut value);
    serde_json::from_value(value.clone())
        .unwrap_or_else(|e| panic!("derived JSON Schema {value} is unsupported by utoipa: {e}"))
}

/// utoipa deserializes its typeless SchemaType::AnyValue from null, although
/// serialization correctly omits `type`. Fill that representation only at schema
/// nodes; a properties map is not itself a schema. Published JSON never has it.
fn prepare_utoipa_schema(value: &mut serde_json::Value) {
    let Some(schema) = value.as_object_mut() else {
        return;
    };
    if schema.contains_key("$ref") {
        return;
    }
    // A combinator node must stay typeless: with the `type: null` placeholder
    // utoipa reads `{anyOf: […]}` as an untyped object and drops the variants,
    // which is how every response union was published as `{}` until #864.
    let combinator = ["anyOf", "oneOf", "allOf"]
        .iter()
        .any(|key| schema.contains_key(*key));
    if !combinator {
        schema.entry("type").or_insert(serde_json::Value::Null);
    }
    if let Some(properties) = schema
        .get_mut("properties")
        .and_then(serde_json::Value::as_object_mut)
    {
        for property in properties.values_mut() {
            prepare_utoipa_schema(property);
        }
    }
    for key in ["items", "additionalProperties"] {
        if let Some(child) = schema.get_mut(key) {
            prepare_utoipa_schema(child);
        }
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(children) = schema
            .get_mut(key)
            .and_then(serde_json::Value::as_array_mut)
        {
            for child in children {
                prepare_utoipa_schema(child);
            }
        }
    }
}

fn json_content(value: serde_json::Value) -> utoipa::openapi::Content {
    utoipa::openapi::Content::new(Some(json_schema(value)))
}

/// The component each Arrow-streaming operation's rows conform to (#1234),
/// keyed by method and router path.
///
/// An Arrow IPC stream is binary to OpenAPI, so without this a client generator
/// learns nothing about the columns. The rows are not hand-described here: each
/// name is the entity's JSON wire component, and
/// `every_arrow_row_component_matches_its_entitys_arrow_schema` asserts the
/// component's properties are exactly the Arrow schema's fields. An Arrow
/// operation missing from this table fails `every_arrow_operation_names_its_rows`.
const ARROW_ROWS: &[(&str, &str, &[&str])] = &[(
    "GET",
    "/v1/orgs/{org}/datasets/{ds}/golden-records",
    // Person datasets stream `GoldenRecord`, account datasets `AcctGoldenRecord`;
    // the dataset's entity type decides, so a page is one or the other.
    &["GoldenRecord", "AcctGoldenRecord"],
)];

/// The row components of an operation's Arrow stream, empty when it streams
/// none.
fn arrow_rows(method: &str, path: &str) -> &'static [&'static str] {
    ARROW_ROWS
        .iter()
        .find(|(m, p, _)| m.eq_ignore_ascii_case(method) && *p == path)
        .map_or(&[], |(_, _, rows)| rows)
}

/// What a request or response header means, for the headers the contract
/// derives (er-api-spec's `errors::REQUEST_HEADERS` / `RESPONSE_HEADERS`).
fn header_doc(name: &str, path: &str) -> String {
    if path == "/v1/orgs/{org}/datasets/{ds}/jobs" {
        match name {
            "Idempotency-Key" => return "A retry key scoped to the workspace. Repeating the same dataset and job options returns the original job (with `Idempotent-Replayed: true`). Reusing a key for different work returns 409. Use 1–255 visible ASCII characters.".into(),
            "Idempotent-Replayed" => return "`true` when the response returns a job created by an earlier request with the same Idempotency-Key.".into(),
            _ => {}
        }
    }
    match name {
        "Idempotency-Key" => "Make the request safely retryable: the same key with the same payload returns the original receipt (with `Idempotent-Replayed: true`) and queues nothing; the same key with a different payload is a 409. Scoped to the dataset and source; at most 255 characters.".to_string(),
        "Idempotent-Replayed" => "`true` when this response replays the receipt of an earlier request with the same Idempotency-Key; absent on a first delivery.".to_string(),
        other => format!("The {other} header."),
    }
}

fn operation_responses(
    envelopes: &[er_api_spec::Envelope],
    typed: &[serde_json::Value],
    arrow_rows: &[&str],
    surface: &er_api_spec::Surface,
    path: &str,
) -> utoipa::openapi::response::Responses {
    use er_api_spec::Envelope;
    use serde_json::json;
    use utoipa::openapi::response::{ResponseBuilder, ResponsesBuilder};
    let mut response = ResponseBuilder::new().description(
        "Successful response. Payload types are described only at envelope granularity.",
    );
    let mut schemas = Vec::new();
    if !typed.is_empty() {
        // Every success body names a registered component: reference it rather
        // than describing the envelope's keys.
        response = ResponseBuilder::new().description("Successful response.");
        schemas.extend(typed.iter().cloned());
    }
    for envelope in envelopes.iter().filter(|_| typed.is_empty()) {
        let schema = match envelope {
            // A bare or typed JSON value can be an array, object or scalar. Do
            // not guess a payload type from the variable's name.
            Envelope::Bare | Envelope::Scalar => json!({}),
            Envelope::Object(keys) => json!({"type":"object", "properties": keys.iter()
                .map(|key|(key.clone(), json!({}))).collect::<serde_json::Map<_,_>>()}),
            Envelope::Page => json!({"type":"object", "properties":{
                "items":{"type":"array","items":{}},
                "next_cursor":{"type":["string","null"]}}, "required":["items","next_cursor"]}),
            Envelope::Arrow => {
                let rows: Vec<serde_json::Value> = arrow_rows
                    .iter()
                    .map(|name| json!({"$ref": format!("#/components/schemas/{name}")}))
                    .collect();
                response = response
                    .description(
                        "Successful response: an Arrow IPC stream (a schema message, then \
                         record batches). Each row is one of the components named in \
                         `x-er-arrow-rows`, column for column, decided by the dataset's \
                         entity type. An empty page still carries the schema.",
                    )
                    .content(
                        "application/vnd.apache.arrow.stream",
                        json_content(json!({
                            "type": "string",
                            "format": "binary",
                            "x-er-arrow-rows": {"oneOf": rows},
                        })),
                    )
                    .header(
                        "x-er-snapshot",
                        utoipa::openapi::header::HeaderBuilder::new()
                            .schema(Some(json_schema(json!({"type": "integer"}))))
                            .description(Some(
                                "The lake snapshot this page was read at. Every page of one \
                                 walk carries the same value: the cursor pins it.",
                            ))
                            .build(),
                    )
                    .header(
                        "x-er-next-cursor",
                        utoipa::openapi::header::HeaderBuilder::new()
                            .schema(Some(json_schema(json!({"type": "string"}))))
                            .description(Some(
                                "Pass as `cursor` for the next page. Absent on the last \
                                 page, which is how a client knows the walk is complete.",
                            ))
                            .build(),
                    );
                continue;
            }
            Envelope::File => {
                // The one file download is an export's artifact, whose media
                // type is the export's format.
                response = response
                    .description(
                        "Successful response: the export's artifact as an attachment, CSV, \
                         JSON Lines or Parquet as the export's `format` says.",
                    )
                    .content(
                        "text/csv",
                        json_content(json!({"type": "string", "format": "binary"})),
                    )
                    .content(
                        "application/x-ndjson",
                        json_content(json!({"type": "string", "format": "binary"})),
                    )
                    .content(
                        "application/vnd.apache.parquet",
                        json_content(json!({"type": "string", "format": "binary"})),
                    );
                continue;
            }
        };
        if !schemas.contains(&schema) {
            schemas.push(schema);
        }
    }
    if !schemas.is_empty() {
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            json!({"anyOf":schemas})
        };
        response = response.content("application/json", json_content(schema));
    }
    for header in &surface.response_headers {
        response = response.header(
            *header,
            utoipa::openapi::header::HeaderBuilder::new()
                .schema(Some(json_schema(json!({"type": "string"}))))
                .description(Some(header_doc(header, path)))
                .build(),
        );
    }
    let mut responses = ResponsesBuilder::new().response("2XX", response.build());
    // Each error status the handler (or a local helper it calls) can answer,
    // derived from its source (#1333): a reference to the shared
    // `components.responses.Error{status}`, whose body is `{detail}`.
    for status in &surface.statuses {
        responses = responses.response(
            status.to_string(),
            utoipa::openapi::Ref::from_response_name(format!("Error{status}")),
        );
    }
    responses
        .response("default", ResponseBuilder::new()
            .description("Application error. Request-extractor or infrastructure rejections may use a different body.")
            .content("application/json", json_content(json!({"type":"object", "properties":{"detail":{"type":"string"}}, "required":["detail"]})))
            .build()).build()
}

/// The component-schema map of an OpenAPI document (`components.schemas`), empty
/// if the document is malformed or carries none.
fn component_schemas(doc: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    doc.get("components")
        .and_then(|c| c.get("schemas"))
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The set of a schema's required field names.
fn required_set(schema: &serde_json::Value) -> std::collections::BTreeSet<String> {
    schema
        .get("required")
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Report component response-schema breaks and operation/request breaks.
/// Removed operations, added path parameters and newly required request fields
/// supplement removed/retyped response properties and dropped required fields.
/// New operations and optional properties are compatible. This is deliberately
/// not a full OpenAPI compatibility engine; the CI gate remains advisory until
/// the first external org key.
#[must_use]
pub fn breaking_changes(base_json: &str, new_json: &str) -> Vec<String> {
    let base: serde_json::Value =
        serde_json::from_str(base_json).unwrap_or(serde_json::Value::Null);
    let new: serde_json::Value = serde_json::from_str(new_json).unwrap_or(serde_json::Value::Null);
    let base_schemas = component_schemas(&base);
    let new_schemas = component_schemas(&new);

    let mut breaks = Vec::new();
    for (name, base_schema) in &base_schemas {
        let Some(new_schema) = new_schemas.get(name) else {
            breaks.push(format!("schema `{name}` was removed"));
            continue;
        };
        // A required field dropped from `required` relaxes the contract a consumer
        // relied on (the field may now be absent).
        let base_required = required_set(base_schema);
        let new_required = required_set(new_schema);
        for field in base_required.difference(&new_required) {
            breaks.push(format!("`{name}.{field}` is no longer required"));
        }
        // A removed property, or a property whose declared `type` changed.
        let base_props = base_schema
            .get("properties")
            .and_then(serde_json::Value::as_object);
        let new_props = new_schema
            .get("properties")
            .and_then(serde_json::Value::as_object);
        if let Some(base_props) = base_props {
            for (field, base_prop) in base_props {
                match new_props.and_then(|p| p.get(field)) {
                    None => breaks.push(format!("`{name}.{field}` was removed")),
                    Some(new_prop) => {
                        if base_prop.get("type") != new_prop.get("type") {
                            breaks.push(format!(
                                "`{name}.{field}` type changed from {} to {}",
                                base_prop.get("type").unwrap_or(&serde_json::Value::Null),
                                new_prop.get("type").unwrap_or(&serde_json::Value::Null)
                            ));
                        }
                    }
                }
            }
        }
    }
    breaks.extend(compatibility::operation_changes(&base, &new));
    breaks.sort();
    breaks
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMITTED: &str = include_str!("../../../../frontend/src/lib/api/openapi.json");

    /// The public result reads E11 promises customers (#521, #1234) each
    /// document their payload: a typed schema or a named Arrow row, never the
    /// envelope-granularity fallback.
    #[test]
    fn every_public_result_read_documents_its_payload() {
        const RESULT_READS: &[&str] = &[
            "/v1/orgs/{org}/datasets/{ds}/golden-records",
            "/v1/orgs/{org}/datasets/{ds}/golden-records/{entity_id}",
            "/v1/orgs/{org}/datasets/{ds}/duplicates",
            "/v1/orgs/{org}/datasets/{ds}/match-scores",
            "/v1/orgs/{org}/datasets/{ds}/merge-plans",
            "/v1/orgs/{org}/datasets/{ds}/runs",
            "/v1/orgs/{org}/datasets/{ds}/runs/{run_id}/entity-events",
        ];
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let opaque: Vec<&str> = RESULT_READS
            .iter()
            .copied()
            .filter(|path| {
                let ok = &doc["paths"][*path]["get"]["responses"]["2XX"];
                assert!(ok.is_object(), "{path} is not a public GET");
                ok["description"]
                    .as_str()
                    .is_none_or(|d| d.contains("envelope granularity"))
            })
            .collect();
        assert_eq!(
            opaque,
            Vec::<&str>::new(),
            "these public result reads document no payload schema"
        );
    }

    /// Every operation the derivation classifies as an Arrow stream names its
    /// row components, so a new Arrow read cannot ship as an opaque binary.
    #[test]
    fn every_arrow_operation_names_its_rows() {
        let source = er_api_spec::operations(
            include_str!("lib.rs"),
            &[
                ("mail", include_str!("mail.rs")),
                ("remote_attempts", include_str!("remote_attempts.rs")),
                ("web_merge", include_str!("web_merge.rs")),
                ("web_unmerge", include_str!("web_unmerge.rs")),
            ],
            &document_schemas(),
        )
        .unwrap();
        let arrow: Vec<_> = source
            .iter()
            .filter(|o| o.responses.contains(&er_api_spec::Envelope::Arrow))
            .collect();
        assert!(
            !arrow.is_empty(),
            "no Arrow operation was derived; the filter is broken"
        );
        let unnamed: Vec<String> = arrow
            .iter()
            .filter(|o| arrow_rows(&o.method, &o.path).is_empty())
            .map(|o| format!("{} {}", o.method, o.path))
            .collect();
        assert_eq!(
            unnamed,
            Vec::<String>::new(),
            "these Arrow reads document no row schema; add them to ARROW_ROWS"
        );
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let rows = &doc["paths"]["/v1/orgs/{org}/datasets/{ds}/golden-records"]["get"]["responses"]
            ["2XX"]["content"]["application/vnd.apache.arrow.stream"]["schema"]["x-er-arrow-rows"]
            ["oneOf"];
        assert_eq!(rows.as_array().map(Vec::len), Some(2), "{rows}");
    }

    #[test]
    fn customer_source_draft_documents_ordered_columns_and_rejections() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let operation = &doc["paths"]["/v1/orgs/{org}/datasets/{ds}/source-drafts"]["post"];
        assert_eq!(
            operation["security"],
            serde_json::json!([{ "bearerAuth": ["admin"] }])
        );
        let mappings = &doc["components"]["schemas"]["SourceDraftIn"]["properties"]["mappings"];
        assert_eq!(mappings["type"], "array");
        assert_eq!(
            mappings["items"]["$ref"],
            "#/components/schemas/SourceColumnMapping"
        );
        for status in ["401", "403", "404", "409", "422"] {
            assert!(
                operation["responses"][status].is_object(),
                "missing {status}"
            );
        }
    }

    #[test]
    fn activation_documents_the_review_and_the_recoverable_receipt() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let path = "/v1/orgs/{org}/datasets/{ds}/source-activations";
        let submit = &doc["paths"][path]["post"];
        let inspect = &doc["paths"][format!("{path}/{{id}}")]["get"];
        assert_eq!(
            submit["security"][0]["bearerAuth"],
            serde_json::json!(["admin"])
        );
        assert_eq!(
            inspect["security"][0]["bearerAuth"],
            serde_json::json!(["viewer"])
        );
        let form = &submit["requestBody"]["content"]["multipart/form-data"]["schema"];
        let draft = &doc["paths"]["/v1/orgs/{org}/datasets/{ds}/source-drafts"]["post"]["requestBody"]
            ["content"]["application/json"]["schema"];
        assert_eq!(&form["properties"]["review"], draft);
        assert_eq!(form["properties"]["file"]["format"], "binary");
        let required = form["required"].as_array().unwrap();
        assert!(
            required.iter().any(|name| name == "file")
                && required.iter().any(|name| name == "review")
        );
        let retry = submit["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|param| param["name"] == "Idempotency-Key")
            .unwrap();
        assert_eq!(retry["required"], true);
        for op in [submit, inspect] {
            assert_eq!(
                op["responses"]["2XX"]["content"]["application/json"]["schema"]["$ref"],
                "#/components/schemas/SourceActivationReceipt"
            );
        }
        for status in ["401", "402", "403", "404", "409", "413", "422", "503"] {
            assert!(submit["responses"][status].is_object(), "missing {status}");
        }
        assert!(submit["responses"]["2XX"]["headers"]["Idempotent-Replayed"].is_object());
    }

    /// Every AI operation is in the PUBLIC contract (#1618), callable with a
    /// tenant key under the role the app uses, with its refusals declared — so
    /// a customer whose organization switched AI off reads, in the contract,
    /// the status they will get, and never meets an undocumented 500.
    #[test]
    fn the_ai_operations_are_public_with_their_refusals_declared() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let ds = "/v1/orgs/{org}/datasets/{ds}";
        let expected: [(&str, String, &str, &[&str]); 11] = [
            (
                "post",
                format!("{ds}/reviews/{{review_id}}/recommend"),
                "steward",
                &["401", "403", "404", "409", "422", "502", "503"],
            ),
            (
                "post",
                format!("{ds}/ai-review"),
                "admin",
                &["401", "403", "404", "409"],
            ),
            (
                "get",
                format!("{ds}/ai-adjudications"),
                "viewer",
                &["401", "403", "404"],
            ),
            (
                "post",
                format!("{ds}/reviews/{{review_id}}/undo-ai"),
                "steward",
                &["401", "403", "404", "409"],
            ),
            (
                "post",
                format!("{ds}/source-analysis"),
                "steward",
                &["401", "403", "404", "409", "422"],
            ),
            (
                "post",
                format!("{ds}/survivorship/suggest"),
                "steward",
                &["401", "403", "404", "409", "422"],
            ),
            (
                "post",
                format!("{ds}/config/explain"),
                "viewer",
                &["401", "403", "404", "409", "422", "502", "503"],
            ),
            (
                "post",
                format!("{ds}/config/draft"),
                "admin",
                &["401", "403", "404", "409", "422", "502", "503"],
            ),
            (
                "post",
                format!("{ds}/config/starter"),
                "admin",
                &["401", "403", "404", "409", "422", "502", "503"],
            ),
            (
                "post",
                format!("{ds}/profile/explain"),
                "viewer",
                &["401", "403", "404", "409", "422", "502", "503"],
            ),
            (
                "post",
                format!("{ds}/golden-records/{{entity_id}}/enrich"),
                "steward",
                &["401", "403", "404", "409", "502", "503"],
            ),
        ];
        for (method, path, role, statuses) in expected {
            let operation = &doc["paths"][&path][method];
            assert!(
                operation.is_object(),
                "{method} {path} is not in the public contract"
            );
            assert_eq!(
                operation["security"],
                serde_json::json!([{ "bearerAuth": [role] }]),
                "{method} {path}"
            );
            for status in statuses {
                assert!(
                    operation["responses"].get(*status).is_some(),
                    "{method} {path} does not declare {status}: {}",
                    operation["responses"]
                );
            }
        }
    }

    /// The row components ARROW_ROWS names are, field for field, the Arrow
    /// schema the read streams: the same set of column names. This is what
    /// keeps the table from becoming a hand-written description.
    #[test]
    fn every_arrow_row_component_matches_its_entitys_arrow_schema() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let schemas = component_schemas(&doc);
        let arrow = |name: &str| -> Vec<String> {
            let schema = match name {
                "GoldenRecord" => er_entities::golden_record::GoldenRecord::arrow_schema(),
                "AcctGoldenRecord" => {
                    er_entities::acct_golden_record::AcctGoldenRecord::arrow_schema()
                }
                other => {
                    panic!("ARROW_ROWS names {other}; map it to its entity's arrow_schema here")
                }
            };
            let mut fields: Vec<String> =
                schema.fields().iter().map(|f| f.name().clone()).collect();
            fields.sort();
            fields
        };
        for (_, _, rows) in ARROW_ROWS {
            for name in *rows {
                let mut properties: Vec<String> = schemas[*name]["properties"]
                    .as_object()
                    .unwrap_or_else(|| panic!("{name} is not an object component"))
                    .keys()
                    .cloned()
                    .collect();
                properties.sort();
                assert_eq!(
                    properties,
                    arrow(name),
                    "{name}'s documented properties differ from the columns its Arrow read streams"
                );
            }
        }
    }

    /// The launch gate's verdicts (#658): an additive change passes, a removed
    /// operation and a retyped property fail under `--strict`, and an
    /// unreadable or non-JSON input is a refusal (64), never a pass.
    #[test]
    fn api_check_passes_additive_and_refuses_breaking_or_unreadable() {
        let dir = std::env::temp_dir().join(format!("er_api_check_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let write = |name: &str, doc: &serde_json::Value| {
            let path = dir.join(name);
            std::fs::write(&path, doc.to_string()).unwrap();
            path.to_string_lossy().into_owned()
        };
        let base_path = write("base.json", &base);

        // Additive: a new operation.
        let mut additive = base.clone();
        additive["paths"]["/v1/new-thing"] = serde_json::json!({"get": {
            "operationId": "get_new_thing", "responses": {"2XX": {"description": "ok"}}}});
        let additive_path = write("additive.json", &additive);
        let strict = |candidate: &str| {
            crate::api_check::run(&[
                base_path.clone(),
                candidate.to_string(),
                "--strict".to_string(),
            ])
        };
        assert_eq!(strict(&additive_path), 0, "an additive change must pass");

        // Breaking: an operation removed.
        let mut removed = base.clone();
        let path = removed["paths"]
            .as_object()
            .unwrap()
            .keys()
            .find(|p| p.contains("/golden-records"))
            .cloned()
            .unwrap();
        removed["paths"].as_object_mut().unwrap().remove(&path);
        assert_eq!(
            strict(&write("removed.json", &removed)),
            2,
            "a removed operation must fail"
        );
        // ...but advisory without --strict.
        assert_eq!(
            crate::api_check::run(&[base_path.clone(), write("removed2.json", &removed)]),
            0
        );

        // Breaking: a property retyped.
        let mut retyped = base.clone();
        retyped["components"]["schemas"]["GoldenRecord"]["properties"]["id"] =
            serde_json::json!({"type": "integer"});
        assert_eq!(
            strict(&write("retyped.json", &retyped)),
            2,
            "a retyped property must fail"
        );

        // Unreadable and malformed inputs refuse.
        assert_eq!(strict("/nonexistent/candidate.json"), 64);
        let junk = dir.join("junk.json");
        std::fs::write(&junk, "<html>AccessDenied</html>").unwrap();
        assert_eq!(strict(&junk.to_string_lossy()), 64);
        assert_eq!(
            crate::api_check::run(&[base_path]),
            64,
            "one file is a usage error"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn public_document_matches_the_committed_document() {
        assert_eq!(
            openapi_json(Audience::Public),
            include_str!("../../../../frontend/src/lib/api/openapi.public.json")
        );
    }

    #[test]
    fn public_operations_are_a_complete_filtered_subset_of_internal() {
        let internal: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let public: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let source = er_api_spec::operations(
            include_str!("lib.rs"),
            &[
                ("mail", include_str!("mail.rs")),
                ("remote_attempts", include_str!("remote_attempts.rs")),
                ("web_merge", include_str!("web_merge.rs")),
                ("web_unmerge", include_str!("web_unmerge.rs")),
            ],
            &document_schemas(),
        )
        .unwrap();
        for operation in &source {
            let method = operation.method.to_lowercase();
            let exported = &public["paths"][&operation.path][&method];
            if er_api_spec::is_public_operation(&operation.path, &operation.role) {
                assert!(exported.is_object());
                assert_eq!(exported, &internal["paths"][&operation.path][&method]);
            } else {
                assert!(exported.is_null(), "leaked {method} {}", operation.path);
            }
        }
        for (path, item) in public["paths"].as_object().unwrap() {
            assert!(!path.starts_with("/v1/internal/"));
            for (method, operation) in item.as_object().unwrap() {
                assert_eq!(operation, &internal["paths"][path][method]);
            }
        }
        assert!(
            public["components"]["securitySchemes"]
                .get("attemptAuth")
                .is_none()
        );
        assert_eq!(
            public["components"]["schemas"],
            internal["components"]["schemas"]
        );
    }

    #[test]
    fn internal_attempt_routes_use_attempt_authentication() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let mut found = 0;
        for (path, item) in doc["paths"].as_object().unwrap() {
            if path.starts_with("/v1/internal/") {
                for operation in item.as_object().unwrap().values() {
                    assert_eq!(
                        operation["security"],
                        serde_json::json!([{"attemptAuth": []}])
                    );
                    found += 1;
                }
            }
        }
        assert!(found >= 4);
    }

    #[test]
    fn operations_cover_the_router_and_generate_typescript_paths() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let paths = doc["paths"].as_object().unwrap();
        assert!(paths.len() > 80, "operation derivation lost the router");
        for route in er_api_spec::routes(include_str!("lib.rs")) {
            for method in er_api_spec::verbs_in(route.handlers) {
                let operation = &paths[route.path][method.to_lowercase()];
                assert!(operation.is_object(), "missing {method} {}", route.path);
                assert!(operation["summary"].as_str().is_some_and(|s| !s.is_empty()));
                for param in er_api_spec::path_params(route.path) {
                    assert!(operation["parameters"].as_array().unwrap().iter().any(|p| {
                        p["name"] == param && p["in"] == "path" && p["required"] == true
                    }));
                }
            }
        }
        let types = include_str!("../../../../frontend/src/lib/api/schema.d.ts");
        assert!(!types.contains("export type paths = Record<string, never>"));
        assert!(types.contains("\"/v1/orgs/{org}/datasets/{ds}/jobs\""));
    }

    #[test]
    fn bearer_security_describes_roles_and_public_health_stays_public() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let scheme = &doc["components"]["securitySchemes"]["bearerAuth"];
        assert_eq!(scheme["type"], "http");
        assert_eq!(scheme["scheme"], "bearer");
        assert!(scheme["description"].as_str().unwrap().contains("erk_"));
        for tool in er_api_spec::derive_tools(include_str!("lib.rs")) {
            let path = crate::rewrite_action_path(&tool.path).unwrap_or_else(|| tool.path.clone());
            let operation = &doc["paths"][&path][tool.method.to_lowercase()];
            if tool.role == "public" {
                assert_eq!(operation["security"], serde_json::json!([]));
            } else {
                assert_eq!(
                    operation["security"],
                    serde_json::json!([{"bearerAuth": [tool.role]}])
                );
            }
        }
    }

    #[test]
    fn response_unions_survive_into_the_document() {
        // Until #864 a `{anyOf: […]}` response lost its variants in the utoipa
        // round trip and was published as `{}`. A handler with two typed
        // success bodies must document both.
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let schema = &doc["paths"]["/v1/orgs/{org}/datasets"]["post"]["responses"]["2XX"]["content"]
            ["application/json"]["schema"];
        assert_eq!(
            schema,
            &serde_json::json!({"anyOf": [
                {"$ref": "#/components/schemas/DatasetProvisioning"},
                {"$ref": "#/components/schemas/DatasetCreated"},
            ]})
        );
    }

    #[test]
    fn the_delivery_contract_declares_its_headers_and_error_statuses() {
        // #1333: a client generated from the contract must see the retry
        // header, the replay marker and the statuses the handler answers.
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let ingest = &doc["paths"]["/v1/orgs/{org}/datasets/{ds}/records/ingest"]["post"];
        let headers: Vec<&str> = ingest["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["in"] == "header")
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(headers, ["Idempotency-Key"]);
        assert!(
            ingest["responses"]["2XX"]["headers"]
                .get("Idempotent-Replayed")
                .is_some()
        );
        for status in ["401", "402", "403", "404", "409", "413", "422"] {
            let reference = ingest["responses"][status]["$ref"].as_str().unwrap();
            let name = reference.rsplit('/').next().unwrap();
            let shared = &doc["components"]["responses"][name];
            assert_eq!(
                shared["content"]["application/json"]["schema"]["required"][0], "detail",
                "{status} carries the detail body"
            );
        }
        let health = &doc["paths"]["/healthz"]["get"]["responses"];
        assert!(
            health.get("401").is_none(),
            "an unauthenticated probe has no 401"
        );
    }

    #[test]
    fn get_responses_agree_with_every_committed_envelope_class() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let ledger: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../frontend/src/lib/api/envelopes.json"
        ))
        .unwrap();
        let mut classes = std::collections::BTreeSet::new();
        for (route, envelope) in ledger.as_object().unwrap() {
            let path = route.strip_prefix("GET ").unwrap();
            if path.starts_with("/v1/internal/") {
                continue;
            }
            let content = &doc["paths"][path]["get"]["responses"]["2XX"]["content"];
            let schema = &content["application/json"]["schema"];
            let class = envelope["envelope"].as_str().unwrap();
            classes.insert(class);
            // A typed response (#864) references a component; the envelope
            // class must still hold of the schema it references.
            let component = |schema: &serde_json::Value| {
                schema["$ref"].as_str().map(|r| {
                    let name = r.strip_prefix("#/components/schemas/").unwrap();
                    let found = &doc["components"]["schemas"][name];
                    assert!(found.is_object(), "{route}: dangling {r}");
                    found.clone()
                })
            };
            // A response typed per entity type (#1234, duplicates) is an
            // `anyOf` of components: the class must hold of every branch.
            let branches: Vec<serde_json::Value> = schema["anyOf"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![schema.clone()]);
            for schema in &branches {
                let typed = component(schema).or_else(|| component(&schema["items"]));
                let resolved = component(schema).unwrap_or_else(|| schema.clone());
                let schema = &resolved;
                match class {
                    // A typed bare value is its component, or an array of it; a
                    // `scalar` was an unresolved typed value, which now resolves.
                    "bare" | "scalar" if typed.is_some() => {}
                    "bare" | "scalar" => assert_eq!(schema, &serde_json::json!({}), "{route}"),
                    "wrapped" => assert!(
                        schema["properties"]
                            .get(envelope["key"].as_str().unwrap())
                            .is_some(),
                        "{route}"
                    ),
                    "record" => {
                        for key in envelope["keys"].as_array().unwrap() {
                            assert!(
                                schema["properties"].get(key.as_str().unwrap()).is_some(),
                                "{route}"
                            );
                        }
                    }
                    "page" => {
                        assert_eq!(schema["properties"]["items"]["type"], "array");
                        assert_eq!(
                            schema["properties"]["next_cursor"]["type"],
                            serde_json::json!(["string", "null"])
                        );
                    }
                    "arrow" => {
                        assert!(content.get("application/json").is_none());
                        assert_eq!(
                            content["application/vnd.apache.arrow.stream"]["schema"]["format"],
                            "binary"
                        );
                    }
                    "file" => {
                        assert!(content.get("application/json").is_none());
                        // Every export format's media type is documented, so a
                        // new format cannot ship undescribed.
                        for format in crate::exports::ExportFormat::ALL {
                            let media = format.content_type().split(';').next().unwrap_or_default();
                            assert_eq!(content[media]["schema"]["format"], "binary", "{media}");
                        }
                    }
                    other => panic!("unsupported ledger class {other}"),
                }
            }
        }
        assert_eq!(
            classes,
            std::collections::BTreeSet::from([
                "bare", "wrapped", "record", "page", "scalar", "arrow", "file"
            ])
        );
    }

    #[test]
    fn upload_optional_body_and_delegated_write_are_described() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        let paths = &doc["paths"];
        let upload = &paths["/v1/orgs/{org}/datasets/{ds}/imports"]["post"];
        assert!(
            upload["requestBody"]["content"]
                .get("application/json")
                .is_none()
        );
        assert_eq!(
            upload["requestBody"]["content"]["multipart/form-data"]["schema"]["required"],
            serde_json::json!(["file"])
        );
        // A typed delivery (#864): the success body references its struct.
        assert_eq!(
            upload["responses"]["2XX"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/DeliveryAccepted"
        );
        assert!(
            doc["components"]["schemas"]["DeliveryAccepted"]["properties"]
                .get("delivery_id")
                .is_some()
        );
        let clear =
            &paths["/v1/orgs/{org}/datasets/{ds}/jobs/{job_id}/tasks/{task_id}/clear"]["post"];
        assert_eq!(clear["requestBody"]["required"], false);
        assert_eq!(
            clear["responses"]["default"]["content"]["application/json"]["schema"]["properties"]["detail"]
                ["type"],
            "string"
        );
        let suspend = &paths["/v1/orgs/{org}/suspend"]["post"];
        assert!(suspend["requestBody"].is_null());
        assert!(
            suspend["responses"]["2XX"]["content"]["application/json"]["schema"]["properties"]
                .get("state")
                .is_some()
        );
    }

    #[test]
    fn secret_columns_are_absent_from_public_contracts() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        for (entity, field) in [
            ("Webhook", "secret"),
            ("ApiKey", "key_hash"),
            ("TaskInstance", "token_hash"),
        ] {
            let schema = &doc["components"]["schemas"][entity];
            assert!(schema.is_object(), "missing {entity}");
            assert!(
                schema["properties"].get(field).is_none(),
                "{entity}.{field} leaked into OpenAPI"
            );
            assert!(
                !required_set(schema).contains(field),
                "{entity}.{field} is required"
            );
            let root =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../frontend/src/lib");
            let binding =
                std::fs::read_to_string(root.join(format!("entities/bindings/{entity}.ts")))
                    .unwrap();
            let types = std::fs::read_to_string(root.join("api/schema.d.ts")).unwrap();
            // Scope this check to the entity component. Create responses may
            // legitimately return a freshly minted secret once.
            let component = types
                .split_once(&format!("        {entity}: "))
                .expect("entity component")
                .1
                .strip_prefix('{')
                .expect("component object")
                .split_once("\n        };")
                .expect("component end")
                .0;
            for text in [binding.as_str(), component] {
                assert!(
                    !text.contains(&format!("{field}:")) && !text.contains(&format!("{field}?:")),
                    "{entity}.{field} leaked into TypeScript"
                );
            }
        }
    }

    /// Populate every storage field, including nullable secrets, so omission
    /// cannot pass merely because a test row happened to contain no credential.
    fn populated_row(name: &str) -> serde_json::Value {
        use er_entity_spec::ColumnType;
        let catalog = er_entities::catalog::catalog();
        let entity = catalog.by_name(name).unwrap();
        serde_json::Value::Object(
            entity
                .columns
                .iter()
                .map(|c| {
                    let value = match c.col_type {
                        ColumnType::Varchar => c
                            .accepted_values
                            .as_ref()
                            .and_then(|values| values.first())
                            .map_or_else(
                                || serde_json::json!(format!("sentinel-{}", c.name)),
                                |value| serde_json::json!(value),
                            ),
                        ColumnType::Json | ColumnType::ListVarchar => {
                            serde_json::json!(["sentinel"])
                        }
                        ColumnType::Bigint => serde_json::json!(1),
                        ColumnType::Double => serde_json::json!(1.25),
                        ColumnType::Boolean => serde_json::json!(true),
                        ColumnType::Date => serde_json::json!("2026-01-01"),
                        ColumnType::Timestamp => serde_json::json!("2026-01-01T00:00:00Z"),
                    };
                    (c.name.clone(), value)
                })
                .collect(),
        )
    }

    fn assert_projection<Row, Public>(name: &str, secret: &str)
    where
        Row: serde::de::DeserializeOwned,
        Public: serde::Serialize + for<'a> From<&'a Row>,
    {
        let mut expected = populated_row(name);
        let row: Row = serde_json::from_value(expected.clone()).unwrap();
        assert!(expected.as_object_mut().unwrap().remove(secret).is_some());
        let actual = serde_json::to_value(Public::from(&row)).unwrap();
        assert_eq!(
            actual, expected,
            "wire conversion must retain all public values and omit {secret}"
        );
    }

    #[test]
    fn generated_wire_serialization_omits_secrets_and_preserves_public_values() {
        assert_projection::<er_entities::webhook::Webhook, er_entities::webhook::WebhookWire>(
            "webhook", "secret",
        );
        assert_projection::<er_entities::api_key::ApiKey, er_entities::api_key::ApiKeyWire>(
            "api_key", "key_hash",
        );
        assert_projection::<
            er_entities::task_instance::TaskInstance,
            er_entities::task_instance::TaskInstanceWire,
        >("task_instance", "token_hash");
    }

    #[test]
    fn component_properties_match_public_columns_for_every_json_entity() {
        let doc: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        for entity in er_entities::catalog::catalog()
            .entities()
            .iter()
            .filter(|e| e.has_wire(er_entity_spec::Wire::Json))
        {
            let name = er_entity_gen::casing::to_pascal_case(&entity.name);
            let actual: std::collections::BTreeSet<_> =
                doc["components"]["schemas"][&name]["properties"]
                    .as_object()
                    .unwrap_or_else(|| panic!("missing {name}"))
                    .keys()
                    .map(String::as_str)
                    .collect();
            let expected = entity
                .columns
                .iter()
                .filter(|c| c.visibility == er_entity_spec::Visibility::Public)
                .map(|c| c.name.as_str())
                .collect();
            assert_eq!(actual, expected, "public schema drift for {name}");
        }
    }

    /// #868: everything the public document must NOT show, in one place and
    /// derived rather than listed: no internal path, no operator operation,
    /// and no entity column whose visibility is not `public`. Observed failing
    /// once per arm before landing (evidence in #868's PR).
    #[test]
    fn the_public_document_exposes_no_internal_surface() {
        let doc: serde_json::Value = serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        let paths = doc["paths"].as_object().expect("paths");
        assert!(paths.len() > 50, "a vacuous public document proves nothing");
        for (path, item) in paths {
            assert!(
                !path.starts_with("/v1/internal/"),
                "internal path {path} is in the public document"
            );
            for (method, op) in item.as_object().expect("path item") {
                let roles: Vec<&str> = op["security"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s["bearerAuth"].as_array())
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .collect();
                assert!(
                    !roles.contains(&"operator"),
                    "operator operation {method} {path} is in the public document"
                );
            }
        }
        let schemas = doc["components"]["schemas"].as_object().expect("schemas");
        let mut checked = 0;
        for entity in er_entities::catalog::catalog().entities() {
            let name = er_entity_gen::casing::to_pascal_case(&entity.name);
            let Some(schema) = schemas.get(&name) else {
                continue;
            };
            let properties = schema["properties"].as_object().expect("properties");
            for column in &entity.columns {
                if column.visibility != er_entity_spec::Visibility::Public {
                    checked += 1;
                    assert!(
                        !properties.contains_key(&column.name),
                        "{name}.{} ({:?}) is in the public document",
                        column.name,
                        column.visibility
                    );
                }
            }
        }
        // ApiKey.key_hash, Webhook.secret, TaskInstance.token_hash at least.
        assert!(checked >= 3, "no non-public column was checked: {checked}");
    }

    #[test]
    fn only_the_public_document_names_where_customers_call() {
        let public: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Public)).unwrap();
        assert_eq!(public["servers"][0]["url"], PUBLIC_API_SERVER);
        let internal: serde_json::Value =
            serde_json::from_str(&openapi_json(Audience::Internal)).unwrap();
        assert!(
            internal.get("servers").is_none(),
            "the internal document describes the in-cluster service, whose address the caller configures"
        );
    }

    #[test]
    fn openapi_json_matches_the_committed_document() {
        assert_eq!(
            openapi_json(Audience::Internal),
            COMMITTED,
            "the committed frontend/src/lib/api/openapi.json is stale; run \
             `cargo run -p er-server --bin er-openapi > frontend/src/lib/api/openapi.json` \
             and regenerate schema.d.ts (pnpm gen:api), then commit"
        );
    }

    /// Entities that declare `wire: [json]` but carry no component schema.
    ///
    /// This is a backlog, not a design. `Wire::Json` means the entity's payloads
    /// cross the JSON wire, so every name here is reachable as JSON with nothing
    /// in the document describing it. The list may **shrink** — register the
    /// `ToSchema` above and delete the line — and must not grow: a new
    /// `wire: [json]` entity fails the test below until someone decides which it
    /// is. Registering one is a public-API decision (it becomes a documented
    /// schema that `er-openapi-check` then tracks for breaking changes), which is
    /// why the gate forces the decision rather than making it.
    ///
    /// Empty since #762: all fifteen entities that founded the list crossed the
    /// wire (every one has a read path in `er-server` serving its rows as JSON),
    /// so all fifteen were registered rather than de-wired.
    const JSON_WIRE_WITHOUT_SCHEMA: &[&str] = &[];

    /// The component schemas `ApiDoc` actually emits, by schema name.
    /// Every component the emitted document derives operations against: the
    /// entities plus the response envelopes, as `add_operations` sees them.
    /// A handler whose bodies span both (an entity wire and an envelope
    /// struct) is typed only against the union.
    fn document_schemas() -> std::collections::BTreeSet<String> {
        let mut doc = ApiDoc::openapi();
        doc.merge(ResponseDoc::openapi());
        doc.components
            .as_ref()
            .expect("components present")
            .schemas
            .keys()
            .cloned()
            .collect()
    }

    fn registered_schemas() -> std::collections::BTreeSet<String> {
        ApiDoc::openapi()
            .components
            .as_ref()
            .expect("components present")
            .schemas
            .keys()
            .cloned()
            .collect()
    }

    /// Entity names declaring `wire: [json]`, as the struct names utoipa keys a
    /// component schema by. The casing comes from the generator's own helper, so
    /// this cannot disagree with how the struct was actually named.
    fn json_wire_schema_names() -> std::collections::BTreeSet<String> {
        let catalog = er_entities::catalog::catalog();
        // Guard the derivation itself. A catalog that came back empty would make
        // every assertion below vacuous — which is exactly the failure this test
        // replaces, where a hard-coded count passed while the real gap grew.
        assert!(
            catalog.entities().len() > 40,
            "catalog derivation looks broken: {} entities",
            catalog.entities().len()
        );
        let names: std::collections::BTreeSet<String> = catalog
            .entities()
            .iter()
            .filter(|e| e.generate.wire.contains(&er_entity_spec::Wire::Json))
            .map(|e| er_entity_gen::casing::to_pascal_case(&e.name))
            .collect();
        assert!(
            names.len() > 20,
            "json-wire derivation looks broken: {} entities",
            names.len()
        );
        names
    }

    #[test]
    fn no_schema_is_registered_for_an_entity_that_is_not_on_the_json_wire() {
        let stray: Vec<_> = registered_schemas()
            .difference(&json_wire_schema_names())
            .cloned()
            .collect();
        assert!(
            stray.is_empty(),
            "{} schema(s) are registered in ApiDoc for entities that do not \
             declare `wire: [json]`, so the document describes a shape the \
             entity does not claim to serialize: {}\n\nEither add `json` to the \
             entity's `generate.wire` or drop the registration.",
            stray.len(),
            stray.join(", ")
        );
    }

    #[test]
    fn every_json_wire_entity_has_a_schema_or_a_declared_gap() {
        // The real invariant, as a set difference rather than a count: an entity
        // declaring the JSON wire either has a component schema or is named in
        // the backlog above. A count could not see a new entity arriving
        // unregistered, because the count did not change.
        let expected_gap: std::collections::BTreeSet<String> = JSON_WIRE_WITHOUT_SCHEMA
            .iter()
            .map(|n| er_entity_gen::casing::to_pascal_case(n))
            .collect();
        let actual_gap: std::collections::BTreeSet<String> = json_wire_schema_names()
            .difference(&registered_schemas())
            .cloned()
            .collect();

        let newly_missing: Vec<_> = actual_gap.difference(&expected_gap).cloned().collect();
        assert!(
            newly_missing.is_empty(),
            "{} entit(ies) declare `wire: [json]` with no component schema and \
             are not in JSON_WIRE_WITHOUT_SCHEMA: {}\n\nRegister the `ToSchema` \
             in ApiDoc (then regenerate openapi.json and schema.d.ts), or add \
             the name to that list with a reason.",
            newly_missing.len(),
            newly_missing.join(", ")
        );

        let stale: Vec<_> = expected_gap.difference(&actual_gap).cloned().collect();
        assert!(
            stale.is_empty(),
            "JSON_WIRE_WITHOUT_SCHEMA names {} entit(ies) that no longer need \
             to be there: {}\n\nDelete those lines — the list is meant to \
             shrink, and a stale entry hides the next real gap.",
            stale.len(),
            stale.join(", ")
        );
    }

    fn doc(schemas: &str) -> String {
        format!(r#"{{"openapi":"3.1.0","components":{{"schemas":{schemas}}}}}"#)
    }

    #[test]
    fn additive_changes_are_not_breaking() {
        let base = doc(
            r#"{"Job":{"type":"object","required":["id"],"properties":{"id":{"type":"string"}}}}"#,
        );
        // A new schema + a new optional property on Job: both backward-compatible.
        let new = doc(
            r#"{"Job":{"type":"object","required":["id"],"properties":{"id":{"type":"string"},"note":{"type":"string"}}},"Org":{"type":"object"}}"#,
        );
        assert_eq!(breaking_changes(&base, &new), Vec::<String>::new());
    }

    #[test]
    fn removed_schema_removed_property_type_change_and_dropped_required_are_breaking() {
        let base = doc(
            r#"{"Job":{"type":"object","required":["id","kind"],"properties":{"id":{"type":"string"},"kind":{"type":"string"},"priority":{"type":"integer"}}},"Org":{"type":"object"}}"#,
        );
        // Org removed; Job.priority removed; Job.id retyped; Job.kind no longer required.
        let new = doc(
            r#"{"Job":{"type":"object","required":["id"],"properties":{"id":{"type":"integer"},"kind":{"type":"string"}}}}"#,
        );
        let breaks = breaking_changes(&base, &new);
        assert!(
            breaks
                .iter()
                .any(|b| b.contains("schema `Org` was removed")),
            "{breaks:?}"
        );
        assert!(
            breaks
                .iter()
                .any(|b| b.contains("`Job.priority` was removed")),
            "{breaks:?}"
        );
        assert!(
            breaks.iter().any(|b| b.contains("`Job.id` type changed")),
            "{breaks:?}"
        );
        assert!(
            breaks
                .iter()
                .any(|b| b.contains("`Job.kind` is no longer required")),
            "{breaks:?}"
        );
    }

    #[test]
    fn the_document_is_compatible_with_itself() {
        let json = openapi_json(Audience::Internal);
        assert_eq!(breaking_changes(&json, &json), Vec::<String>::new());
    }
}
