//! `er-cli` — orchestrate the ER pipeline stages over a real DuckLake lake (P2).
//!
//! The parity-gated stage crates (`er-ingest`, `er-standardize`, `er-match`,
//! `er-reconcile`, `er-golden`) each produce their relation as SQL/logic over a
//! dedupe-core `Session`. This crate wires them into the S4.0 run sequence
//! writing the ACTUAL lake relations (`lake.main.*`), so the whole pipeline runs
//! in Rust against DuckLake — the step that retires Python `src/er`.
//!
//! DuckLake runs locally: the catalog is a `sqlite:`/`.ducklake` file and
//! `data_path` a local Parquet directory (no Postgres/object-store needed).
//! Engine `__dedupe__*` intermediates stay in the native temp catalog;
//! dedupe-core enforces that.
//!
//! This is built up stage by stage; ingest + standardize land first.

/// The `er` command-line surface. It lives in the library, not in `src/main.rs`,
/// so the deployed image can host every entry point in one binary rather than
/// shipping three copies of statically-linked DuckDB — see `rust/Dockerfile`
/// and the multicall dispatch in `er-server`'s `main`.
pub mod cli;
mod dictionary;
mod pair_budget;
pub use dictionary::{parse_dictionary_csv, read_dictionary_file};
pub mod golden_task;
pub mod grain;
pub mod profile;
pub mod related;
pub mod survivorship_preview;
pub mod survivorship_stats;
pub mod transform_preview;

use std::path::Path;

use anyhow::Result;
use dedupe_core::Session;
use dedupe_core::Settings;
use dedupe_core::predict::run_predict_with_tf;
use dedupe_core::session::SessionOptions;
use dedupe_core::session::ducklake::DuckLakeConfig;
use er_config::Config;
use er_ingest::landing::{land_base_delivery, land_full_refresh};
use std::collections::BTreeMap;

use er_ids::DeterministicV7Factory;
use er_match::{build_frozen_tf_tables, load_model};
use er_reconcile::assertions::{Assertion, AssertionKind};
use er_reconcile::cluster::label_propagate;
use er_reconcile::never_cut::{PathEdge, never_cut_fixpoint};
use er_reconcile::reconcile::{
    DEPARTED, MEMBER_REMOVED, PlannedEvent, RETIRED, reconcile_plan, sort_planned_events,
};
use er_standardize::{
    build_acct_int_std_records, build_acct_int_std_records_staged, build_int_std_records,
    build_int_std_records_staged,
};
use std::collections::BTreeSet;

/// The lake relations this crate reads/writes, fully qualified.
pub const RAW_RECORDS: &str = "lake.main.raw_records";
pub const INT_STD_RECORDS: &str = "lake.main.int_std_records";
/// Account standardized records (`entity_type: account`), the Account analogue of
/// [`INT_STD_RECORDS`].
pub const ACCT_INT_STD_RECORDS: &str = "lake.main.acct_int_std_records";
pub const MATCH_SCORES: &str = "lake.main.match_scores";
/// What the last successful match pass scored, and under which model — the
/// ledger an incremental pass diffs the corpus against.
pub const SCORED_RECORDS: &str = "lake.main.scored_records";
pub const ENTITY_MEMBERSHIP: &str = "lake.main.entity_membership";
pub const ENTITIES: &str = "lake.main.entities";
pub const ENTITY_EVENTS: &str = "lake.main.entity_events";
pub const GOLDEN_LINEAGE: &str = "lake.main.golden_lineage";
pub const GOLDEN_RECORDS: &str = "lake.main.golden_records";
/// Account golden projections (`entity_type: account`), analogues of
/// [`GOLDEN_LINEAGE`]/[`GOLDEN_RECORDS`]. The scoring + entity tables
/// (match_scores, entity_membership, entities) are SHARED and entity-agnostic —
/// one lake holds one entity_type (the config carries exactly one), so there is
/// no `acct_match_scores`/`acct_entities`.
pub const ACCT_GOLDEN_LINEAGE: &str = "lake.main.acct_golden_lineage";
pub const ACCT_GOLDEN_RECORDS: &str = "lake.main.acct_golden_records";
/// Steward golden field overrides (mass-update); applied over golden_records.
pub const GOLDEN_OVERRIDES: &str = "lake.main.golden_overrides";
/// Steward record overlays (protect/suppress), keyed `(record_key, kind)`.
pub const RECORD_OVERLAYS: &str = "lake.main.record_overlays";
pub const RUNS: &str = "lake.main.runs";
/// Per-run resolution metrics, so the dashboard can show a trend.
pub const METRIC_SNAPSHOTS: &str = "lake.main.metric_snapshots";
/// Per-record data-quality scores. Absent until `data_quality` is configured.
pub const RECORD_QUALITIES: &str = "lake.main.record_qualities";
pub const REVIEW_QUEUE: &str = "lake.main.review_queue";
pub const ASSERTIONS: &str = "lake.main.assertions";
pub const INGEST_BATCHES: &str = "lake.main.ingest_batches";
/// The nickname lexicon `int_std_records` reads — a temp relation (read
/// cross-catalog while the lake write runs), seeded per session.
pub const LEXICON: &str = "nickname_variants";
/// The ignore-words dictionary an `ignore_words` transform reads — a temp
/// relation seeded per session, like the lexicon. The name is owned by
/// `er-config` (the renderer bakes it into the generated SQL); this is the
/// seeder's alias for it.
pub const IGNORE_WORDS: &str = er_config::IGNORE_WORDS_RELATION;

/// The temp macro the `ignore_words` transform's rendered SQL calls — same
/// owner/alias arrangement as [`IGNORE_WORDS`].
pub const IGNORE_WORDS_MACRO: &str = er_config::IGNORE_WORDS_MACRO;

/// Open a session with a local DuckLake catalog attached as `lake`. `catalog` is
/// the ATTACH metadata (a `.ducklake`/`sqlite:` path); `data_path` is where
/// Parquet data is written.
///
/// # Errors
/// Propagates the dedupe-core session open / DuckLake attach errors.
pub fn open_lake(catalog: &str, data_path: &str) -> Result<Session> {
    open_lake_with(catalog, data_path, None)
}

/// [`open_lake`] with DuckLake's `METADATA_SCHEMA` attach option.
/// `catalog_schema` is the schema inside a shared Postgres metadata database
/// that holds this lake's own catalog tables — how several datasets share one
/// `er_t_<org>` database as fully disjoint lakes. `None` for file catalogs,
/// which take no such option (the file is the isolation).
///
/// # Errors
/// Propagates the dedupe-core session open / DuckLake attach errors.
pub fn open_lake_with(
    catalog: &str,
    data_path: &str,
    catalog_schema: Option<&str>,
) -> Result<Session> {
    let mut session =
        Session::open_in_memory(SessionOptions::deterministic().with_baked_extensions())?;
    session.attach_ducklake(&DuckLakeConfig {
        metadata: catalog.to_string(),
        data_path: Some(data_path.to_string()),
        metadata_schema: catalog_schema.map(str::to_string),
        ..DuckLakeConfig::default()
    })?;
    Ok(session)
}

/// Seed the nickname lexicon (variant_a, variant_b, active) as a temp relation.
///
/// # Errors
/// Propagates the session SQL error.
pub fn seed_lexicon(session: &Session, rows: &[(String, String)]) -> Result<()> {
    // Re-seedable. A session that runs the pipeline twice — which is what an
    // incremental batch after a base run IS — otherwise died here on "table
    // nickname_variants already exists", because this used a bare CREATE. The
    // lexicon is a session-local projection of the caller's rows, so replacing
    // it is a no-op in content whenever the rows are the same.
    session.execute_batch(&format!("drop table if exists {LEXICON}"))?;
    if rows.is_empty() {
        // Empty VALUES is a syntax error; an entity type with no nickname lexicon
        // (e.g. accounts) seeds an empty typed table instead. The non-empty path
        // below is unchanged, so the person corpus is byte-identical.
        session.execute_batch(&format!(
            "create table {LEXICON} (variant_a varchar, variant_b varchar, active boolean)"
        ))?;
        return Ok(());
    }
    let values: Vec<String> = rows
        .iter()
        .map(|(a, b)| {
            format!(
                "('{}', '{}', true)",
                a.replace('\'', "''"),
                b.replace('\'', "''")
            )
        })
        .collect();
    session.execute_batch(&format!(
        "create table {LEXICON} as select * from (values {}) as t(variant_a, variant_b, active)",
        values.join(", ")
    ))?;
    Ok(())
}

/// Seed the ignore-words dictionary (word, dictionary, active) as a temp
/// relation plus the [`IGNORE_WORDS_MACRO`] temp macro the `ignore_words`
/// transform's rendered SQL actually calls — the stop-words sibling of
/// [`seed_lexicon`]. The macro carries the same rows as a `map` literal
/// (dictionary → word list) because DuckDB's binder rejects subqueries inside
/// the lambda the transform renders; the relation stays for inspection and
/// fingerprint parity with the lexicon.
///
/// # Errors
/// Propagates the session SQL error.
pub fn seed_ignore_words(session: &Session, rows: &[(String, String)]) -> Result<()> {
    // Re-seedable for the same reason seed_lexicon is: a session that runs
    // the pipeline twice must not die on "table ignore_words already exists".
    session.execute_batch(&format!("drop table if exists {IGNORE_WORDS}"))?;
    let lit = |v: &str| format!("'{}'", v.replace('\'', "''"));
    if rows.is_empty() {
        // The empty typed table, so a config that declares the transform
        // still plans and runs — the dictionary simply matches nothing.
        session.execute_batch(&format!(
            "create table {IGNORE_WORDS} (word varchar, dictionary varchar, active boolean)"
        ))?;
    } else {
        let values: Vec<String> = rows
            .iter()
            .map(|(w, d)| format!("({}, {}, true)", lit(w), lit(d)))
            .collect();
        session.execute_batch(&format!(
            "create table {IGNORE_WORDS} as select * from (values {}) as t(word, dictionary, active)",
            values.join(", ")
        ))?;
    }
    // The flat `dictionary ‖ chr(31) ‖ word` entry list the transform reads
    // (chr(31) is the hash's unit separator; the write path refuses control
    // characters, so the encoding cannot collide). Empty is a well-typed
    // empty list, so the transform plans identically either way.
    let body = if rows.is_empty() {
        "cast([] as varchar[])".to_string()
    } else {
        let entries: Vec<String> = rows
            .iter()
            .map(|(w, d)| lit(&format!("{d}\u{1f}{w}")))
            .collect();
        format!("[{}]", entries.join(", "))
    };
    session.execute_batch(&format!(
        "create or replace temp macro {IGNORE_WORDS_MACRO}() as {body}"
    ))?;
    Ok(())
}

/// S4.1 ingest: land one source's delivery into `lake.main.raw_records` (created
/// on first call). `full_refresh` tombstones this source's omitted keys.
///
/// # Errors
/// Propagates the raw_records DDL / landing errors.
pub fn run_ingest(
    session: &Session,
    config: &Config,
    source: &str,
    csv_text: &str,
    ingest_batch_id: &str,
    ingested_at: &str,
    full_refresh: bool,
) -> Result<usize> {
    // The S5 registry DDL (idempotent), so repeated deliveries append to one
    // relation and a fresh lake gets the declared NOT NULLs.
    create_ddl_table(session, "raw_records")?;
    let spec = config
        .sources
        .get(source)
        .ok_or_else(|| anyhow::anyhow!("unknown source {source:?}"))?;
    let land = if full_refresh {
        land_full_refresh
    } else {
        land_base_delivery
    };
    land(
        session,
        source,
        spec,
        csv_text,
        ingest_batch_id,
        ingested_at,
    )
}

/// S4.2 standardize: (re)build `lake.main.int_std_records` from raw_records.
///
/// # Errors
/// Propagates the standardization SQL error.
pub fn run_standardize(session: &Session, config: &Config, run_at: &str) -> Result<()> {
    if config.entity_type.is_person() {
        session.execute_batch(&format!("drop table if exists {INT_STD_RECORDS}"))?;
        build_int_std_records(
            session,
            config,
            RAW_RECORDS,
            LEXICON,
            INT_STD_RECORDS,
            run_at,
        )
    } else {
        session.execute_batch(&format!("drop table if exists {ACCT_INT_STD_RECORDS}"))?;
        build_acct_int_std_records(session, config, RAW_RECORDS, ACCT_INT_STD_RECORDS, run_at)
    }
}

/// The committed model a `full` match scores against (S4.3.2): the frozen match
/// settings + the frozen `tf_lookup` snapshot keyed by `(model_version,
/// tf_snapshot_id)`.
pub struct MatchModel<'a> {
    pub settings_json: &'a str,
    pub tf_csv_path: &'a Path,
    pub model_version: &'a str,
    pub tf_snapshot_id: &'a str,
}

/// One member of a run's matching ensemble (E5b): a model and the registry name
/// the config selected it by.
///
/// Members union at the corpus threshold, so a member carries no threshold of
/// its own yet — see [`er_config::ModelSpec`] for why that field waits for the
/// code that would read it.
pub struct EnsembleMember<'a> {
    pub model: MatchModel<'a>,
    /// The `matching_models.name` this member came from. Load-bearing in the run
    /// ledger's composite identity (so a drift message names which member
    /// moved) and in diagnostics; scoring itself keys on
    /// `(model_version, tf_snapshot_id)`.
    pub name: &'a str,
}

/// The identity the RUN LEDGER records for an ensemble, and therefore what the
/// drift guard compares across runs.
///
/// A single member renders as its bare `model_version`, byte-identical to what
/// a pre-ensemble run wrote — otherwise every existing tenant's next
/// incremental run would see a fingerprint drift and be promoted to a full
/// rebuild it does not need.
///
/// Several members render as `name=version` joined by `+`, in the published
/// config's order. Composite rather than a hash because this string is a
/// user-facing diagnostic: the guard's refusal reads
/// `model_version last=… now=…`, and an operator needs to see WHICH member
/// changed. It is also why the whole ensemble has to appear here at all —
/// recording one member's version would leave a change to any other member
/// invisible to the guard, so an incremental run would never be promoted and
/// the changed member would never score the existing corpus. Silently.
#[must_use]
pub fn ensemble_identity(members: &[EnsembleMember]) -> (String, String) {
    if let [only] = members {
        return (
            only.model.model_version.to_string(),
            only.model.tf_snapshot_id.to_string(),
        );
    }
    let mut versions: Vec<String> = Vec::with_capacity(members.len());
    let mut snapshots: Vec<String> = Vec::with_capacity(members.len());
    for m in members {
        versions.push(format!("{}={}", m.name, m.model.model_version));
        snapshots.push(format!("{}={}", m.name, m.model.tf_snapshot_id));
    }
    (versions.join("+"), snapshots.join("+"))
}

/// The `evidence` JSON expression (S4.3.5): `gamma_<col>` + `mw_<col>` for every
/// comparison, `mw_tf_adj_<col>` where the model carries the TF adjustment, and
/// the whole-pair `match_weight`. Valid wherever the retained prediction columns
/// are in scope (requires `retain_intermediate`, which `run_match` sets).
fn evidence_json(settings: &Settings) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in &settings.comparisons {
        let g = c.gamma_column_name();
        let mw = c.mw_column_name();
        parts.push(format!("'{g}', {g}"));
        parts.push(format!("'{mw}', {mw}"));
        if c.has_tf_adjustments() {
            let adj = c.mw_tf_adj_column_name();
            parts.push(format!("'{adj}', {adj}"));
        }
    }
    parts.push("'match_weight', match_weight".to_string());
    format!("json_object({})", parts.join(", "))
}

/// One candidate entity for an unsaved record.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct ResolveCandidate {
    /// The record the payload matched.
    pub record_key: String,
    /// The entity that record currently belongs to, when it belongs to one. A
    /// record that has never been through reconcile has no entity yet, and
    /// saying `null` is more honest than inventing one.
    pub entity_id: Option<String>,
    pub match_probability: f64,
    /// The score as the product shows it: the 1–100 projection's display
    /// integer (`dedupe_core::confidence`), so a caller rendering this never
    /// maps the probability itself.
    pub confidence: i64,
    /// Which band the score falls in under the org's thresholds:
    /// `auto_merge` / `review` / `reject`.
    pub band: String,
    /// Per-comparison evidence behind the score (the waterfall the review queue shows), keyed by each comparison's
    /// output column `<c>`: `gamma_<c>` is the comparison level the pair
    /// reached, `mw_<c>` that level's match weight (log2 Bayes factor),
    /// `mw_tf_adj_<c>` the term-frequency adjustment (only on comparisons with
    /// term frequencies), and `match_weight` the pair's total. The prefixes are
    /// a fixed contract: a model declaring others is refused at upload.
    pub evidence: serde_json::Value,
}

/// What resolving an unsaved record returned.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct ResolveResult {
    pub candidates: Vec<ResolveCandidate>,
    /// The single value a form or an ingestion pipeline branches on: the best
    /// candidate's band (`auto_merge` / `review`), `reject` when there are none,
    /// or `ambiguous` when candidates in two or more different entities each
    /// clear `auto_merge` — the record would merge into either, so no one
    /// entity is the answer and a person should decide.
    pub decision: String,
    /// The lake snapshot the corpus was read at, so a caller can tell whether it
    /// resolved against fresh data.
    pub snapshot: i64,
}

/// The two matching dictionaries a corpus is standardized with — the synonym
/// lexicon and the ignore-words set — carried together because everything that
/// re-standardizes (a run, a resolve probe) must see the same pair the corpus
/// saw. Empty slices are the zero state.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dictionaries<'a> {
    pub lexicon: &'a [(String, String)],
    pub ignore_words: &'a [(String, String)],
}

/// The standardized corpus of the config's entity type: one lake holds one type,
/// and the account corpus is its own relation (#529, #1368).
#[must_use]
pub fn std_corpus(config: &Config) -> &'static str {
    std_relation(config.entity_type)
}

/// Score an UNSAVED record against the resolved corpus and return its candidate
/// entities, without writing anything.
///
/// This is the online "resolve this record" capability: a form, an ingestion
/// pipeline or a middleware layer posts a record and learns, before saving it,
/// which entity it belongs to and how confident that is. It is how the engine
/// embeds in someone else's system rather than owning the data.
///
/// The payload goes through **the same standardization the corpus went
/// through** — the same normalizers, the same nickname lexicon, the same
/// declared source column mapping — because a score is only meaningful between
/// comparably prepared values. That is why this renders the corpus's own
/// standardization generators against a temp table instead of normalizing the
/// payload some cheaper way. It renders them staged
/// (`build_int_std_records_staged`): each repeated value computed once, which is
/// the same rows for a fraction of the planning (#1429).
///
/// Nothing is committed: the payload lands in the session's own catalog (never
/// `lake.main`), and the only lake access is a read. A caller that wants the
/// record saved sends it to the import path afterwards.
///
/// # Errors
/// Returns an error when the source is not declared in the config, when the
/// model will not load, or when the lake read fails. A corpus that has never
/// been standardized yields no candidates rather than an error — a first record
/// legitimately matches nothing.
pub fn resolve_record(
    session: &Session,
    config: &Config,
    model: &MatchModel,
    source: &str,
    payload: &serde_json::Value,
    dictionaries: Dictionaries<'_>,
    limit: usize,
) -> Result<ResolveResult> {
    resolve_record_cached(
        &mut ResolveCache::default(),
        session,
        config,
        model,
        source,
        payload,
        dictionaries,
        limit,
    )
}

/// What a long-lived resolve session keeps between requests (#1429). Both
/// parts are keyed by everything they depend on, so a stale entry is rebuilt,
/// never served:
///
/// - the frozen term-frequency tables, by CSV path, model version and TF
///   snapshot: they are read from the CSV once, not once per request;
/// - the whole corpus with its precomputed blocking keys, indexed, by lake
///   snapshot, relation and column set. A call's indexed lookups copy its
///   candidates' rows out of it; neither the lake nor a data file is read.
///
/// A cache belongs to one [`Session`]: it names that session's temp tables.
#[derive(Default)]
pub struct ResolveCache {
    tf: Option<(String, Vec<dedupe_core::session::TableHandle>)>,
    keys: Option<String>,
    /// A content hash of the dictionaries last seeded into the session: an
    /// unchanged lexicon and ignore-words list is not re-seeded per call.
    dictionaries: Option<u64>,
    /// The corpus as Parquet files, for a session that holds no lake handle
    /// (a DuckDB-file catalog, which a held handle would lock).
    detached: Option<DetachedCorpus>,
    /// The change stamp at which detaching was refused, so a dataset that falls
    /// back to the lake does not retry the detach on every call.
    refused: Option<String>,
    /// Whether this cache outlives the call. A one-off call (`resolve_record`)
    /// filters the lake corpus directly in one scan: building the key table
    /// first would cost a second scan that nothing reuses.
    persistent: bool,
    /// The detached corpus's view, by the change stamp its files were listed
    /// at. Registering it reads every data file's schema, so it is registered
    /// once per listing, not once per call.
    corpus_view: Option<(String, dedupe_core::session::TableHandle)>,
}

impl ResolveCache {
    /// A cache for a session kept across requests: the blocking keys are cached
    /// in memory, keyed by lake snapshot.
    #[must_use]
    pub fn persistent() -> Self {
        Self {
            persistent: true,
            ..Self::default()
        }
    }

    /// Resolve from these Parquet files instead of an attached lake.
    pub fn set_detached(&mut self, detached: Option<DetachedCorpus>) {
        self.detached = detached;
    }

    /// Record that the corpus could not be detached at this change stamp.
    pub fn refuse(&mut self, stamp: &str) {
        self.detached = None;
        self.refused = Some(stamp.to_string());
    }

    /// The change stamp at which detaching was last refused, if any.
    #[must_use]
    pub fn refused_stamp(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The change stamp the current detached corpus was read at, if any.
    #[must_use]
    pub fn detached_stamp(&self) -> Option<&str> {
        self.detached.as_ref().map(|d| d.stamp.as_str())
    }
}

/// What a lake-free resolve session reads instead of the lake catalog (#1429):
/// the standardized corpus and the membership as `read_parquet` over the data
/// files the lake listed, and the snapshot they were listed at. A DuckDB-file
/// catalog takes a lock that would shut the writing run out, so a session kept
/// between requests must not hold it; it reads the lake's immutable data files
/// directly, and re-lists them when the catalog changes (`stamp`).
#[derive(Clone, Debug)]
pub struct DetachedCorpus {
    corpus: String,
    membership: Option<String>,
    snapshot: i64,
    stamp: String,
}

/// The session temp table a detached resolve reads the membership from.
const RESOLVE_MEMBERSHIP: &str = "__resolve_membership";

/// Prepare a session for a detached resolve while it has the lake attached:
/// the corpus as its data files, the membership copied into a session temp
/// table, and the snapshot. The caller detaches the lake afterwards.
///
/// The membership is copied rather than read from its files, because a table
/// that incremental runs keep appending to carries delete files and inlined rows,
/// and only the catalog applies those exactly.
///
/// `Ok(Err(reason))` when the corpus cannot be read from its files alone
/// (missing, empty, delete files, or rows inlined in the catalog). The caller
/// then resolves through the lake.
///
/// # Errors
/// Propagates the catalog reads and the copy.
pub fn detach_corpus(
    session: &Session,
    config: &Config,
    stamp: &str,
) -> Result<std::result::Result<DetachedCorpus, String>> {
    let corpus_rel = std_corpus(config);
    let Some(corpus) = relation_files(session, corpus_rel)? else {
        return Ok(Err(format!(
            "{corpus_rel} is not readable from its data files alone \
             (missing, empty, delete files, or inlined rows)"
        )));
    };
    let membership = session
        .copy_lake_table(
            "entity_membership",
            &[
                "record_key".to_string(),
                "entity_id".to_string(),
                "assigned_at".to_string(),
                "run_id".to_string(),
            ],
            RESOLVE_MEMBERSHIP,
        )?
        .then(|| RESOLVE_MEMBERSHIP.to_string());
    Ok(Ok(DetachedCorpus {
        corpus,
        membership,
        snapshot: session.latest_snapshot_version().unwrap_or(0),
        stamp: stamp.to_string(),
    }))
}

/// Attach a DuckLake catalog to an existing session, as [`open_lake_with`]
/// attaches one to a new session: for a long-lived reader that attaches only
/// to refresh and then detaches.
///
/// # Errors
/// Propagates the attach.
pub fn attach_lake(
    session: &mut Session,
    catalog: &str,
    data_path: &str,
    catalog_schema: Option<&str>,
) -> Result<()> {
    session.attach_ducklake(&DuckLakeConfig {
        metadata: catalog.to_string(),
        data_path: Some(data_path.to_string()),
        metadata_schema: catalog_schema.map(str::to_string),
        ..DuckLakeConfig::default()
    })?;
    Ok(())
}

/// `read_parquet([...])` over one lake relation's data files, or `None` when
/// they would not reproduce the table exactly (`Session::lake_data_files`).
/// A resolve reads it once per listing, into its in-memory corpus copy.
fn relation_files(lake: &Session, relation: &str) -> Result<Option<String>> {
    Ok(lake.lake_data_files(relation)?.map(|files| {
        let listed = files
            .iter()
            .map(|f| format!("'{}'", f.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(", ");
        format!("read_parquet([{listed}], union_by_name = true)")
    }))
}

/// The in-memory database a resolve session keeps its corpus copy in,
/// compressed: a temp table would hold every string uncompressed.
const RESOLVE_CACHE_DB: &str = "__resolve_cache";

/// The cached corpus rows with their precomputed blocking keys.
const RESOLVE_ROWS: &str = "__resolve_cache.main.corpus";

/// Where the prefilter's time went, logged with `resolve timings` (#1429). On
/// er-dev the prefilter cost about 120 ms against about 5 ms locally, and the
/// phase total could not say which step, or why.
#[derive(Default)]
struct PrefilterTimings {
    /// Reading the probe's own blocking-key values.
    keys_ms: f64,
    /// The indexed lookups that copy the candidates out of the cached corpus.
    lookup_ms: f64,
}

/// The views and tables one resolve call creates, dropped when it returns.
/// Without this, a session kept between requests gained three views and three
/// scored tables on every call, about 400 KB each time (#1429).
#[derive(Default)]
struct CallObjects {
    views: Vec<String>,
    tables: Vec<String>,
}

impl CallObjects {
    fn view(&mut self, handle: &dedupe_core::session::TableHandle) {
        self.views.push(handle.physical.clone());
    }

    fn table(&mut self, handle: &dedupe_core::session::TableHandle) {
        self.tables.push(handle.physical.clone());
    }

    /// Views first: a view over a dropped table would be left dangling.
    fn drop_all(self, session: &Session) -> Result<()> {
        let statements: Vec<String> = self
            .views
            .iter()
            .map(|v| format!("drop view if exists {v};"))
            .chain(
                self.tables
                    .iter()
                    .map(|t| format!("drop table if exists {t};")),
            )
            .collect();
        if !statements.is_empty() {
            session.execute_batch(&statements.join("\n"))?;
        }
        Ok(())
    }
}

/// [`resolve_record`] with a [`ResolveCache`] kept across calls on the same
/// session. The answer is identical; only the per-request setup changes.
///
/// # Errors
/// As [`resolve_record`].
#[allow(clippy::too_many_arguments)] // resolve_record's inputs plus its cache
pub fn resolve_record_cached(
    cache: &mut ResolveCache,
    session: &Session,
    config: &Config,
    model: &MatchModel,
    source: &str,
    payload: &serde_json::Value,
    dictionaries: Dictionaries<'_>,
    limit: usize,
) -> Result<ResolveResult> {
    let entered = std::time::Instant::now();
    if !config.sources.contains_key(source) {
        let known: Vec<&str> = config.sources.keys().map(String::as_str).collect();
        anyhow::bail!(
            "source {source:?} is not in the active config (known: {})",
            known.join(", ")
        );
    }
    let mut settings = load_model(model.settings_json)?;
    settings.retain_intermediate = true;

    // The corpus. A lake that has never standardized has nothing to match
    // against, which is a legitimate answer rather than a failure. An account
    // dataset's standardized corpus is its own relation (#529).
    let corpus_rel = std_corpus(config);
    let detached = cache.detached.clone();
    let mut objects = CallObjects::default();
    let registered = match &detached {
        Some(d) => match &cache.corpus_view {
            Some((stamp, view)) if *stamp == d.stamp => Ok(view.clone()),
            _ => {
                if let Some((_, stale)) = cache.corpus_view.take() {
                    session.execute_batch(&format!("drop view if exists {}", stale.physical))?;
                }
                session
                    .register_table(&d.corpus, corpus_rel)
                    .inspect(|view| cache.corpus_view = Some((d.stamp.clone(), view.clone())))
            }
        },
        None => session
            .register_lake_table(corpus_rel, corpus_rel)
            .inspect(|view| objects.view(view)),
    };
    let corpus = match registered {
        Ok(handle) => handle,
        Err(e) if is_missing_table(&e.to_string(), corpus_rel) => {
            return Ok(ResolveResult {
                candidates: Vec::new(),
                decision: "reject".to_string(),
                snapshot: 0,
            });
        }
        Err(e) => return Err(e.into()),
    };

    // The payload, standardized exactly as an ingested record would be. The
    // synthetic ids are deliberately recognisable: if one ever shows up in the
    // lake, something wrote what it should not have.
    // Re-seed rather than seed: this session may already have run a pipeline
    // (the server reuses one per request, and a test may resolve after a full
    // run), and `seed_lexicon` creates the table outright. Re-seeding with the
    // same pairs is a no-op in content, and the lexicon has to be present or
    // standardization cannot expand nicknames — which would make the probe
    // incomparable to the corpus it is being scored against.
    // A persistent cache seeds them once per content (#1429): a production
    // lexicon is large, and re-inserting it on every call was CPU the probe
    // did not need.
    let started = std::time::Instant::now();
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let dictionaries_hash = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        dictionaries.lexicon.hash(&mut hasher);
        dictionaries.ignore_words.hash(&mut hasher);
        hasher.finish()
    };
    if !cache.persistent || cache.dictionaries != Some(dictionaries_hash) {
        session.execute_batch(&format!("drop table if exists {LEXICON}"))?;
        seed_lexicon(session, dictionaries.lexicon)?;
        // The probe must see the same ignore-words dictionary the corpus was
        // standardized with, for the same reason it re-seeds the lexicon above.
        session.execute_batch(&format!("drop table if exists {IGNORE_WORDS}"))?;
        seed_ignore_words(session, dictionaries.ignore_words)?;
        cache.dictionaries = Some(dictionaries_hash);
    }
    let seeded = started.elapsed();
    let probe_id = "__resolve_probe";
    let raw = "__resolve_raw";
    let std = "__resolve_std";
    session.execute_batch(&format!("drop table if exists {raw}"))?;
    session.execute_batch(&format!("drop table if exists {std}"))?;
    let payload_literal = payload.to_string().replace('\'', "''");
    let source_literal = source.replace('\'', "''");
    session.execute_batch(&format!(
        "create table {raw} as select
             '{probe_id}' as id,
             '{source_literal}' as source_system,
             '{probe_id}' as source_record_id,
             '{payload_literal}'::json as payload,
             '{probe_id}' as content_hash,
             false as is_deleted,
             cast(null as timestamp) as deleted_at,
             '{probe_id}' as ingest_batch_id,
             now() as ingested_at,
             now() as created_at,
             now() as updated_at"
    ))?;
    // Only the probe's own source: the standardization SQL is one arm per
    // declared source, and planning the others for a one-row probe was most of
    // its cost (#1429).
    let mut probe_config = config.clone();
    probe_config.sources.retain(|name, _| name == source);
    // Staged: the corpus's normalizers with each repeated value computed once.
    // Inline, one record's standardization rendered its payload fields 83 times
    // over and planning them was over half the request (#1429).
    if config.entity_type.is_person() {
        build_int_std_records_staged(
            session,
            &probe_config,
            raw,
            LEXICON,
            std,
            "1970-01-01 00:00:00",
        )?;
    } else {
        build_acct_int_std_records_staged(session, &probe_config, raw, std, "1970-01-01 00:00:00")?;
    }

    let probe = session.register_table(std, std)?;
    objects.view(&probe);
    let standardized = started.elapsed();
    // Only the corpus records some blocking rule can pair with the probe (#1429).
    // Blocking already limits the comparisons to those pairs, and the term
    // frequencies are frozen, so the scores are identical; what changes is that
    // the per-request concat no longer copies the whole standardized corpus.
    let candidates_table = "__resolve_candidates";
    session.execute_batch(&format!("drop table if exists {candidates_table}"))?;
    let mut prefilter = PrefilterTimings::default();
    let corpus = match blocking_prefilter(&settings.blocking_rules) {
        Some(Prefilter { raw: condition, .. }) if !cache.persistent => {
            session.execute_batch(&format!(
                "create temp table {candidates_table} as
                 select __c.* from {corpus} __c, {std} __p where {condition}",
                corpus = corpus.physical,
            ))?;
            let candidates = session.register_table(candidates_table, corpus_rel)?;
            objects.view(&candidates);
            candidates
        }
        Some(Prefilter {
            keys,
            probes,
            scan,
            columns,
            ..
        }) => {
            let snapshot = match &detached {
                Some(d) => d.stamp.clone(),
                None => session.latest_snapshot_version().unwrap_or(0).to_string(),
            };
            let key = format!(
                "{snapshot}|{corpus_rel}|{}|{}",
                columns.join(","),
                keys.iter()
                    .map(|(n, e)| format!("{n}={e}"))
                    .collect::<Vec<_>>()
                    .join(";")
            );
            if cache.keys.as_deref() != Some(key.as_str()) {
                // The whole corpus, each row with its precomputed keys, in a
                // compressed in-memory database: a call reads its candidates
                // from here, never from Parquet. Reading even one row from a
                // data file decodes the whole row group holding it, so a probe
                // whose candidates sat in five of er-dev's fifteen files decoded
                // five files per call, about 120 ms of its prefilter on one CPU,
                // cached bytes or not (#1429). An attached-catalog session read
                // them through the lake on every call instead.
                let source = match &detached {
                    Some(d) => d.corpus.clone(),
                    None => corpus.physical.clone(),
                };
                let projection = std::iter::once("__c.*".to_string())
                    .chain(keys.iter().map(|(name, expr)| format!("{expr} as {name}")))
                    .collect::<Vec<_>>()
                    .join(", ");
                let lap = std::time::Instant::now();
                session.execute_batch(&format!(
                    "ATTACH IF NOT EXISTS ':memory:' AS {RESOLVE_CACHE_DB} (COMPRESS);
                     create or replace table {RESOLVE_ROWS} as
                     select {projection} from {source} __c"
                ))?;
                // An index per precomputed key, so a call looks up the probe's
                // keys instead of scanning every corpus key (#1429).
                for (name, _) in &keys {
                    session.execute_batch(&format!(
                        "create index __resolve_{name} on {RESOLVE_ROWS} ({name})"
                    ))?;
                }
                // Once per corpus change: what the copy cost to build and hold.
                let size = session
                    .query_scratch_strings(&format!(
                        "select (select count(*) from {RESOLVE_ROWS}), memory_usage \
                         from pragma_database_size() where database_name = '{RESOLVE_CACHE_DB}'"
                    ))
                    .ok()
                    .and_then(|rows| rows.into_iter().next())
                    .unwrap_or_default();
                tracing::info!(
                    build_ms = ms(lap.elapsed()),
                    rows = size.first().map_or("", String::as_str),
                    memory = size.get(1).map_or("", String::as_str),
                    "resolve corpus cached"
                );
                cache.keys = Some(key);
            }
            // The candidates: an indexed point lookup per precomputed key with
            // the probe's own value (a NULL key matches nothing, as `=` would),
            // plus a scan for any rule without one. Each lookup returns its
            // rows whole: the index fetches them directly, where filtering the
            // copy by row id scanned every row group holding a candidate. A
            // record two rules both find is kept once. The corpus's own column
            // list, so the keys stay behind.
            let columns = corpus
                .columns
                .iter()
                .map(|c| format!("__c.\"{}\"", c.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(", ");
            let mut lookups = Vec::new();
            if !probes.is_empty() {
                let select = probes
                    .iter()
                    .map(|e| format!("typeof({e})::varchar, ({e})::varchar"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let lap = std::time::Instant::now();
                let probe_row = session
                    .query_scratch_strings(&format!("select {select} from {std} __p"))?
                    .into_iter()
                    .next()
                    .unwrap_or_default();
                prefilter.keys_ms = ms(lap.elapsed());
                for (i, (name, _)) in keys.iter().enumerate() {
                    let (Some(ty), Some(value)) = (probe_row.get(2 * i), probe_row.get(2 * i + 1))
                    else {
                        continue;
                    };
                    if ty == "NULL" || value == "NULL" {
                        continue;
                    }
                    lookups.push(format!(
                        "select __c.rowid as __rid, {columns} from {RESOLVE_ROWS} __c \
                         where __c.{name} = cast('{}' as {ty})",
                        value.replace('\'', "''")
                    ));
                }
            }
            if !scan.is_empty() {
                lookups.push(format!(
                    "select __c.rowid as __rid, {columns} from {RESOLVE_ROWS} __c, {std} __p \
                     where {}",
                    scan.join(" or ")
                ));
            }
            let found = if lookups.is_empty() {
                format!("select __c.rowid as __rid, {columns} from {RESOLVE_ROWS} __c where false")
            } else {
                lookups.join("\nunion all\n")
            };
            let lap = std::time::Instant::now();
            session.execute_batch(&format!(
                "create temp table {candidates_table} as
                 select * exclude (__rid) from ({found})
                 qualify row_number() over (partition by __rid) = 1"
            ))?;
            prefilter.lookup_ms = ms(lap.elapsed());
            let candidates = session.register_table(candidates_table, corpus_rel)?;
            objects.view(&candidates);
            candidates
        }
        None => corpus,
    };
    let prefiltered = started.elapsed();
    let corpus_concat = dedupe_core::predict::materialize_concat(session, &corpus)?;
    objects.table(&corpus_concat);
    let corpus_candidates: i64 = session
        .query_scratch_strings(&format!("select count(*) from {}", corpus_concat.physical))
        .ok()
        .and_then(|rows| {
            rows.first()
                .and_then(|r| r.first())
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(-1);
    let probe_concat = dedupe_core::predict::materialize_concat(session, &probe)?;
    objects.table(&probe_concat);
    let tf_key = format!(
        "{}|{}|{}",
        model.tf_csv_path.display(),
        model.model_version,
        model.tf_snapshot_id
    );
    if cache.tf.as_ref().map(|(k, _)| k.as_str()) != Some(tf_key.as_str()) {
        let tables = build_frozen_tf_tables(
            session,
            &settings,
            model.tf_csv_path,
            model.model_version,
            model.tf_snapshot_id,
        )?;
        cache.tf = Some((tf_key, tables));
    }
    let tf_tables = cache
        .tf
        .as_ref()
        .map(|(_, t)| t.clone())
        .unwrap_or_default();
    let prepared = started.elapsed();
    let scored = dedupe_core::incremental::predict_between(
        session,
        &settings,
        &corpus_concat,
        &probe_concat,
        &tf_tables,
        None,
    )?;
    objects.table(&scored);

    // Project the corpus side, its current entity, and the evidence. The
    // membership join is a LEFT join: a record that has not been reconciled yet
    // is still a legitimate candidate, it just has no entity id to report.
    let predicted = started.elapsed();
    let uid = &settings.unique_id_column;
    let evidence = evidence_json(&settings);
    let review_low = config.thresholds.review_low;
    let auto_merge = config.thresholds.auto_merge;
    let membership_source = match &detached {
        Some(d) => d.membership.clone(),
        None => session
            .register_lake_table("entity_membership", "entity_membership")
            .inspect(|view| objects.view(view))
            .is_ok()
            .then(|| ENTITY_MEMBERSHIP.to_string()),
    };
    let membership_ok = membership_source.is_some();
    let membership_rel = membership_source.unwrap_or_default();
    // Newest membership row per record. `entity_membership` carries
    // `assigned_at` + `run_id` rather than an active flag, so a record that has
    // been through several runs has several rows and the latest is the one that
    // describes it now. A plain join would report an entity the record has since
    // left.
    let membership_join = if membership_ok {
        format!(
            "left join (
                 select record_key, entity_id,
                        row_number() over (
                            partition by record_key
                            order by assigned_at desc, run_id desc
                        ) as rn
                 from {membership_rel}
             ) m on m.record_key = corpus_key and m.rn = 1"
        )
    } else {
        String::new()
    };
    let entity_select = if membership_ok {
        "m.entity_id"
    } else {
        "cast(null as varchar)"
    };
    let rows = session.query_scratch_strings(&format!(
        "with scored as (
             select case when \"{uid}_l\" = '{probe_id}' then \"{uid}_r\" else \"{uid}_l\" end
                        as corpus_key,
                    match_probability,
                    {evidence} as evidence
             from {preds}
             where \"{uid}_l\" <> \"{uid}_r\" and match_probability >= {review_low}
         )
         select corpus_key,
                {entity_select},
                cast(match_probability as varchar),
                cast(evidence as varchar)
         from scored
         {membership_join}
         order by match_probability desc, corpus_key
         limit {limit}",
        preds = scored.physical,
    ))?;

    let candidates: Vec<ResolveCandidate> = rows
        .iter()
        .map(|r| {
            let probability: f64 = r[2].parse().unwrap_or(0.0);
            ResolveCandidate {
                record_key: r[0].clone(),
                entity_id: Some(r[1].clone()).filter(|v| !v.is_empty()),
                match_probability: probability,
                confidence: dedupe_core::confidence::Confidence::from_probability(probability)
                    .display(),
                band: band_for(probability, review_low, auto_merge).to_string(),
                evidence: serde_json::from_str(&r[3]).unwrap_or(serde_json::Value::Null),
            }
        })
        .collect();

    // Clean up the probe tables so a reused session cannot leak one resolve into
    // the next, and drop everything else this call created (#1429).
    objects.drop_all(session)?;
    session.execute_batch(&format!("drop table if exists {raw}"))?;
    session.execute_batch(&format!("drop table if exists {std}"))?;
    session.execute_batch(&format!("drop table if exists {candidates_table}"))?;

    // One event per call with where the time went, so a slow deployment can be
    // read from its logs rather than reproduced (#1429).
    tracing::info!(
        setup_ms = ms(started.duration_since(entered)),
        seed_ms = ms(seeded),
        standardize_ms = ms(standardized.saturating_sub(seeded)),
        prefilter_ms = ms(prefiltered.saturating_sub(standardized)),
        prepare_ms = ms(prepared.saturating_sub(prefiltered)),
        predict_ms = ms(predicted.saturating_sub(prepared)),
        select_ms = ms(started.elapsed().saturating_sub(predicted)),
        total_ms = ms(started.elapsed()),
        corpus_candidates,
        persistent = cache.persistent,
        prefilter_keys_ms = prefilter.keys_ms,
        prefilter_lookup_ms = prefilter.lookup_ms,
        "resolve timings"
    );
    let decision = decide(&candidates).to_string();
    Ok(ResolveResult {
        candidates,
        decision,
        snapshot: match &detached {
            Some(d) => d.snapshot,
            None => session.latest_snapshot_version().unwrap_or(0),
        },
    })
}

/// The corpus-side filter for a one-record probe: every blocking rule, in both
/// orientations, with the corpus aliased `__c` and the probe `__p` (#1429).
/// `None` when a rule explodes arrays, which a row filter cannot express, so the
/// caller keeps the whole corpus.
struct Prefilter {
    /// Every rule in both orientations over the corpus (`__c`) and the probe
    /// (`__p`): what a one-off call filters the corpus with.
    raw: String,
    /// The precomputed key expressions over the corpus, by key column.
    keys: Vec<(String, String)>,
    /// Each key's expression over the probe (`__p`), in `keys` order.
    probes: Vec<String>,
    /// The rules with no precomputable key, both orientations each: scanned.
    scan: Vec<String>,
    /// Every column a rule reads, for the asymmetric terms.
    columns: Vec<String>,
}

fn blocking_prefilter(rules: &[dedupe_core::blocking::BlockingRule]) -> Option<Prefilter> {
    if rules.is_empty() || rules.iter().any(|r| !r.arrays_to_explode.is_empty()) {
        return None;
    }
    let mut raw = Vec::new();
    let mut keys = Vec::new();
    let mut probes = Vec::new();
    let mut scan = Vec::new();
    let mut columns = BTreeSet::new();
    for rule in rules {
        let both = format!(
            "({}) or ({})",
            rewrite_rule_aliases(&rule.sql, "__c", "__p"),
            rewrite_rule_aliases(&rule.sql, "__p", "__c")
        );
        raw.push(both.clone());
        columns.extend(rule_columns(&rule.sql));
        // A rule `f(l) = f(r)` holds exactly when f(corpus) = f(probe), in
        // either orientation, so f(corpus) can be computed once per refresh.
        if let Some(f) = symmetric_key(&rule.sql) {
            let name = format!("__k{}", keys.len());
            keys.push((name, rewrite_rule_aliases(&f, "__c", "__c")));
            probes.push(rewrite_rule_aliases(&f, "__p", "__p"));
        } else {
            scan.push(both);
        }
    }
    Some(Prefilter {
        raw: raw.join(" or "),
        keys,
        probes,
        scan,
        columns: columns.into_iter().collect(),
    })
}

/// The `f` of a blocking rule written `f(l) = f(r)`: one top-level `=`, the
/// left side reading only `l.` and the right side its exact `l`/`r` mirror.
/// `None` for anything else, which then stays a per-call condition.
fn symmetric_key(sql: &str) -> Option<String> {
    let chars: Vec<char> = sql.chars().collect();
    let (mut depth, mut in_literal, mut split) = (0i32, false, None);
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\'' => in_literal = !in_literal,
            '(' if !in_literal => depth += 1,
            ')' if !in_literal => depth -= 1,
            '=' if !in_literal && depth == 0 => {
                let before = i.checked_sub(1).map(|j| chars[j]);
                let after = chars.get(i + 1).copied();
                if matches!(before, Some('<' | '>' | '!' | '='))
                    || matches!(after, Some('=' | '>'))
                    || split.is_some()
                {
                    return None;
                }
                split = Some(i);
            }
            _ => {}
        }
    }
    let at = split?;
    let lhs: String = chars[..at].iter().collect::<String>().trim().to_string();
    let rhs: String = chars[at + 1..]
        .iter()
        .collect::<String>()
        .trim()
        .to_string();
    // Only `l.` on the left, and the right is the left with l and r swapped.
    let left_only = rewrite_rule_aliases(&lhs, "l", "\u{2}") == lhs;
    (left_only && rewrite_rule_aliases(&rhs, "r", "l") == lhs).then_some(lhs)
}

/// Every column a blocking rule reads through its `l.`/`r.` aliases, bare or
/// double-quoted, so the cached key table carries exactly what the prefilter
/// evaluates.
fn rule_columns(sql: &str) -> BTreeSet<String> {
    let marked = rewrite_rule_aliases(sql, "\u{1}", "\u{1}");
    let mut columns = BTreeSet::new();
    let mut rest = marked.as_str();
    while let Some(at) = rest.find("\u{1}.") {
        rest = &rest[at + 2..];
        let column: String = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.chars().take_while(|c| *c != '"').collect()
        } else {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect()
        };
        if !column.is_empty() {
            columns.insert(column);
        }
    }
    columns
}

/// A blocking rule with its `l.` and `r.` table aliases renamed. An alias is a
/// bare `l` or `r` directly before a `.`, not inside a single-quoted literal and
/// not the tail of a longer identifier (`col.` and `"l".x` are left alone).
fn rewrite_rule_aliases(sql: &str, left: &str, right: &str) -> String {
    let chars: Vec<char> = sql.chars().collect();
    let mut out = String::with_capacity(sql.len() + 8);
    let mut in_literal = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            in_literal = !in_literal;
            out.push(c);
            i += 1;
            continue;
        }
        let starts_identifier = i == 0
            || !(chars[i - 1].is_ascii_alphanumeric()
                || chars[i - 1] == '_'
                || chars[i - 1] == '"');
        if !in_literal
            && starts_identifier
            && (c == 'l' || c == 'r')
            && chars.get(i + 1) == Some(&'.')
        {
            out.push_str(if c == 'l' { left } else { right });
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The resolve decision over candidates sorted best-first: `ambiguous` when
/// `auto_merge` candidates span two or more entities (an unreconciled record
/// counts as its own), otherwise the best candidate's band, or `reject`.
fn decide(candidates: &[ResolveCandidate]) -> &str {
    let merging: std::collections::BTreeSet<&str> = candidates
        .iter()
        .filter(|c| c.band == "auto_merge")
        .map(|c| c.entity_id.as_deref().unwrap_or(c.record_key.as_str()))
        .collect();
    if merging.len() > 1 {
        return "ambiguous";
    }
    candidates.first().map_or("reject", |c| c.band.as_str())
}

/// Which threshold band a probability falls in. The same three-band policy the
/// batch path applies, so an online decision and a batch one agree.
fn band_for(probability: f64, review_low: f64, auto_merge: f64) -> &'static str {
    if probability >= auto_merge {
        "auto_merge"
    } else if probability >= review_low {
        "review"
    } else {
        "reject"
    }
}

/// What a run would cost before it runs: how many pairs each blocking rule
/// generates, and the largest blocks the first rule produces.
///
/// This is the answer to the competitor's hard three-hour analysis cap, whose
/// documented workaround is "split your dataset with filters or raise the
/// confidence floor". Both are guesses made blind. Blocking decides the entire
/// cost of a run — the comparison count is what the engine actually works
/// through — so the fix is to show the number first rather than to cap the
/// clock.
///
/// `n_largest` surfaces the other half of the problem: one pathological key
/// (every record with a blank postcode, say) can dominate a run even when the
/// total looks fine. The largest-block list names it.
///
/// Commits nothing. The concat is materialized into the session's scratch space
/// exactly as `preview_match` does, and the lake is only ever read.
///
/// # Errors
/// Propagates model-load / lake-read errors. A blocking rule that is not a pure
/// equi-join has no block breakdown; the per-rule counts are still returned and
/// `largest_blocks` comes back empty rather than failing the whole estimate.
pub fn estimate_blocking(
    session: &Session,
    config: &Config,
    settings_json: &str,
    rules: &[String],
    n_largest: usize,
) -> Result<BlockingEstimate> {
    let settings = load_model(settings_json)?;
    let corpus = std_corpus(config);
    let input = session.register_lake_table(corpus, corpus)?;
    let refs: Vec<(&dedupe_core::session::TableHandle, &str)> = vec![(&input, corpus)];
    let concat = dedupe_core::predict::materialize_concat_multi(session, &refs, &settings)?;

    let counts = dedupe_core::blocking_analysis::count_comparisons_from_blocking_rules(
        session, &settings, &concat, rules,
    )?;
    let per_rule: Vec<BlockingRuleEstimate> = counts
        .iter()
        .map(|c| BlockingRuleEstimate {
            blocking_rule: c.blocking_rule.clone(),
            match_key: c.match_key,
            marginal_pairs: c.marginal_comparison_count,
            cumulative_pairs: c.cumulative_comparison_count,
            // Set below, once the block breakdown is attempted per rule.
            has_block_breakdown: false,
        })
        .collect();
    let total_possible = counts
        .first()
        .map_or(0, |c| c.total_possible_comparison_count);

    // The largest blocks of EVERY rule, not just the first.
    //
    // Only a pure equi-join has blocks to report; a rule carrying a filter
    // condition has no breakdown, which is a limitation rather than a finding.
    // That distinction now reaches the wire as `has_block_breakdown`, because
    // an absent breakdown and an empty one used to be indistinguishable — and
    // "no large blocks" reads as reassurance when nothing was measured.
    let mut largest_blocks: Vec<LargestBlockEstimate> = Vec::new();
    let mut per_rule = per_rule;
    if n_largest > 0 {
        for entry in &mut per_rule {
            let index = usize::try_from(entry.match_key).unwrap_or(usize::MAX);
            let Some(rule) = rules.get(index) else {
                continue;
            };
            match dedupe_core::blocking_analysis::n_largest_blocks(
                session, &settings, &concat, rule, n_largest,
            ) {
                Ok(Some(blocks)) => {
                    entry.has_block_breakdown = true;
                    largest_blocks.extend(blocks.into_iter().map(|b| LargestBlockEstimate {
                        match_key: entry.match_key,
                        // `scored_pairs` borrows, so take it before the move.
                        pairs: b.scored_pairs(settings.link_type),
                        rows: b.count_l,
                        key_values: b.key_values,
                    }));
                }
                // A rule with no breakdown leaves `has_block_breakdown` false.
                Ok(None) => {}
                // A block read failing is not worth losing the whole estimate:
                // the per-rule counts are the number that decides the run's
                // cost, and they are already computed.
                Err(e) => eprintln!(
                    "blocking estimate: no block breakdown for rule {}: {e}",
                    entry.match_key
                ),
            }
        }
    }

    Ok(BlockingEstimate {
        total_possible_pairs: total_possible,
        candidate_pairs: per_rule.last().map_or(0, |r| r.cumulative_pairs),
        per_rule,
        largest_blocks,
    })
}

/// One blocking rule's contribution to the candidate set.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct BlockingRuleEstimate {
    pub blocking_rule: String,
    pub match_key: i64,
    /// Pairs this rule adds that no earlier rule already generated — the number
    /// that says whether the rule is pulling its weight.
    pub marginal_pairs: i64,
    pub cumulative_pairs: i64,
    /// Whether this rule's largest blocks could be enumerated. False for a rule
    /// carrying a filter condition, which has no block breakdown at all.
    ///
    /// On the wire because the alternative is silence: with no flag, a rule
    /// that CANNOT be broken down looks exactly like one that was examined and
    /// found to have no large blocks, which reads as reassurance about a rule
    /// nobody measured.
    pub has_block_breakdown: bool,
}

/// A blocking key whose block is large enough to dominate a run.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct LargestBlockEstimate {
    /// Which rule this block belongs to, since every rule is now broken down
    /// rather than only the first.
    pub match_key: i64,
    pub key_values: Vec<String>,
    /// The pairs a run SCORES in this block, under this model's link type.
    pub pairs: i64,
    /// Rows carrying this key value. Reported beside the pairs because the two
    /// answer different questions — how much work, and how lopsided the data —
    /// and because `pairs` is quadratic in `rows`, which is the whole reason one
    /// value can dominate a run.
    pub rows: i64,
}

/// What a run would cost, before running it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct BlockingEstimate {
    /// Every pair the corpus could produce — what resolution would cost with no
    /// blocking at all.
    pub total_possible_pairs: i64,
    /// What the declared rules actually generate: the number that decides the
    /// run's cost.
    pub candidate_pairs: i64,
    pub per_rule: Vec<BlockingRuleEstimate>,
    pub largest_blocks: Vec<LargestBlockEstimate>,
}

/// S4.3 match (full mode): score `int_std_records` with FROZEN TF against the
/// committed model and MERGE the canonical pairs at or above `review_low` into
/// `lake.main.match_scores` (S5 schema: canonical endpoints, model/snapshot keys,
/// both content hashes, the `evidence` waterfall, `is_active`). Learned params
/// stay frozen; `retain_intermediate` is turned on (scoring_settings, S4.3.4) so
/// the evidence columns survive.
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors.
pub fn run_match(
    session: &Session,
    config: &Config,
    model: &MatchModel,
    review_low: f64,
    run_id: &str,
    scored_at: &str,
) -> Result<()> {
    run_match_ensemble(
        session,
        config,
        &[EnsembleMember {
            model: MatchModel { ..*model },
            name: SOLE_MEMBER_NAME,
        }],
        review_low,
        run_id,
        scored_at,
    )
}

/// The registry name a single-model run reports for its one member. Never
/// rendered into the run ledger (a one-member ensemble records its bare
/// `model_version`; see [`ensemble_identity`]), so this is diagnostics only.
/// The implicit single member's name: a config with no `models:` list scores
/// as a one-member ensemble called this. Public because both orchestrators
/// build that slice — the composed entry here and the DAG's `init` body.
pub const SOLE_MEMBER_NAME: &str = "default";

/// S4.3 match (full mode) for an ENSEMBLE: every member scores the whole
/// corpus, and each member's pairs at or above `review_low` are merged into
/// `lake.main.match_scores` under that member's own
/// `(model_version, tf_snapshot_id)` key. A pair therefore carries one row per
/// member that scored it, and the edge read unions them — which is what makes
/// two models "vote" without either erasing the other.
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors.
pub fn run_match_ensemble(
    session: &Session,
    config: &Config,
    members: &[EnsembleMember],
    review_low: f64,
    run_id: &str,
    scored_at: &str,
) -> Result<()> {
    assert!(
        !members.is_empty(),
        "a run always scores with at least one member"
    );
    let input = full_match_input(session, config)?;
    for member in members {
        pair_budget::check(
            session,
            config,
            member.name,
            &load_model(member.model.settings_json)?,
            &input.table.physical,
            None,
        )?;
    }
    // Retire the non-members ONCE, with the whole live set. Doing it per member
    // would retire the members scored earlier in this very loop — which is
    // precisely the bug E5a fixed for the single-model case, reappearing inside
    // the ensemble. That is why `score_member_full` does no retirement of its
    // own. Disjoint from the per-member invalidation inside it (that one only
    // ever touches its own model identity's rows), so the order between the two
    // does not matter.
    let live: Vec<(&str, &str)> = members
        .iter()
        .map(|m| (m.model.model_version, m.model.tf_snapshot_id))
        .collect();
    retire_other_models(session, &live, run_id, scored_at)?;

    // E5b-2d: a `then_run` member skips pairs the members BEFORE it already
    // matched. Accumulated in declaration order, which is why `models:` is a
    // list — "after the members declared above me" has no meaning in a map.
    let thresholds = member_thresholds(config, members);
    let mut earlier: Vec<(&str, &str, f64)> = Vec::new();
    for (index, member) in members.iter().enumerate() {
        let cascade = matches!(
            config.models.get(index).map(|m| m.mode),
            Some(er_config::CombineMode::ThenRun)
        )
        .then_some(earlier.as_slice());
        score_member_full(
            session, &input, member, review_low, run_id, scored_at, cascade,
        )?;
        earlier.push((
            member.model.model_version,
            member.model.tf_snapshot_id,
            thresholds[index],
        ));
    }
    Ok(())
}

/// Each member's auto-merge threshold, defaulting to the corpus-wide one.
///
/// Shared with `resolve_ensemble` rather than duplicated: a cascade that cut
/// pairs at one threshold while clustering used another would skip work on the
/// strength of a decision nothing else made.
///
/// `models` and `members` are parallel by construction — the dispatcher
/// resolves one member per spec, in order — but a mismatch would silently pair
/// a threshold with the wrong model, so it falls back to the corpus-wide
/// threshold rather than zipping a shorter list.
fn member_thresholds(config: &Config, members: &[EnsembleMember]) -> Vec<f64> {
    let auto_merge = config.thresholds.auto_merge;
    if config.models.len() == members.len() {
        config
            .models
            .iter()
            .map(|spec| spec.threshold.unwrap_or(auto_merge))
            .collect()
    } else {
        vec![auto_merge; members.len()]
    }
}

/// S4.3.4 INCREMENTAL match for an ensemble (E5b-2b): every member scores only
/// what it has not already scored, and returns what each one did.
///
/// Returned per member rather than aggregated because the members can land in
/// different modes — a newly added member has no ledger and falls back to a
/// full pass while its siblings reuse — and an aggregate would have to pick one
/// word for two different things.
///
/// This used to be refused for `members.len() > 1`, and three things had to
/// change before it could be true:
///
/// 1. **The ledger is keyed per (record, model identity).** It was keyed on
///    `record_key` alone, and `sync_scored_ledger` runs once per member, so the
///    second member's sync rewrote the first member's rows to its own identity
///    — a two-member pass left a ledger claiming only the last member had
///    scored anything, and "member B has not scored record X" had nowhere to be
///    true.
/// 2. **The delta filters by the member's identity.** Without it a record
///    scored by member A counts as scored for member B, so B never sees it and
///    the pair stays unscored under B forever.
/// 3. **The reuse gate asks whether THIS member has scored**, not whether the
///    ledger holds exactly one identity — which for an ensemble is never true,
///    so the old gate would have fallen back to a full pass every time.
///
/// Retirement happens inside each member's pass with the WHOLE live set, which
/// is idempotent, so the members cannot retire each other.
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors.
pub fn run_match_ensemble_incremental(
    session: &Session,
    config: &Config,
    members: &[EnsembleMember],
    review_low: f64,
    run_id: &str,
    scored_at: &str,
    segment: Option<&str>,
) -> Result<Vec<MatchDelta>> {
    assert!(
        !members.is_empty(),
        "a run always scores with at least one member"
    );
    let live: Vec<(&str, &str)> = members
        .iter()
        .map(|m| (m.model.model_version, m.model.tf_snapshot_id))
        .collect();
    members
        .iter()
        .map(|member| {
            run_match_partial(
                session,
                config,
                &PartialPass {
                    member,
                    live: &live,
                    review_low,
                    run_id,
                    scored_at,
                    segment,
                },
            )
        })
        .collect()
}

/// How many candidate pairs a member scored, and whether the cascade cut any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairsScored {
    /// Candidate pairs the blocking rules generated.
    pub blocked: usize,
    /// Candidate pairs that actually reached scoring. Equal to `blocked` for an
    /// `and_run` member.
    pub scored: usize,
}

/// Predict for one member, skipping pairs an EARLIER member already matched
/// when the member is `then_run` (E5b-2d).
///
/// Composed from `dedupe_core`'s three public stages — concat, block, score —
/// rather than calling `run_predict_with_tf`, which fuses them. The engine is
/// not edited: this is the same discipline E11a used, and it is what keeps the
/// four golden suites out of the change.
///
/// **The cut is between blocking and scoring, and that placement is the whole
/// point.** Filtering after prediction would give the same edges and none of
/// the saving, because scoring — the comparison SQL, the TF lookups, the
/// logistic combination — is the expensive half. `run_predict_chunked` already
/// establishes that scoring a subset of blocked pairs is a supported shape.
fn predict_member(
    session: &Session,
    settings: &dedupe_core::settings::Settings,
    input: &dedupe_core::session::TableHandle,
    tf_tables: &[dedupe_core::session::TableHandle],
    cascade_after: Option<&[(&str, &str, f64)]>,
) -> Result<(dedupe_core::session::TableHandle, PairsScored)> {
    let concat = dedupe_core::predict::materialize_concat(session, input)?;
    let blocked = dedupe_core::predict::materialize_blocked_pairs(session, settings, &concat)?;
    let blocked_n = count_rows(session, &blocked.physical)?;

    let (blocked, scored_n) = match cascade_after {
        // Nothing earlier has matched anything, so there is nothing to skip.
        None | Some([]) => (blocked, blocked_n),
        Some(earlier) => {
            let matched = earlier
                .iter()
                .map(|(mv, snap, threshold)| {
                    format!(
                        "select rec_a_key, rec_b_key from {MATCH_SCORES} \
                         where is_active and model_version = '{}' \
                           and tf_snapshot_id = '{}' and match_probability >= {threshold}",
                        mv.replace('\'', "''"),
                        snap.replace('\'', "''")
                    )
                })
                .collect::<Vec<_>>()
                .join("\nunion\n");
            // Blocked pairs are already canonical (`uid_l < uid_r`), and
            // `rec_a_key`/`rec_b_key` are `least`/`greatest` of the same uid —
            // so the anti-join is direct rather than needing a re-canonicalise.
            let kept = "__cascade_blocked";
            session.execute_batch(&format!("drop table if exists {kept}"))?;
            session.execute_batch(&format!(
                "create temp table {kept} as
                 select b.* from {} b
                 where not exists (
                     select 1 from ({matched}) m
                      where m.rec_a_key = b.join_key_l and m.rec_b_key = b.join_key_r
                 )",
                blocked.physical
            ))?;
            let n = count_rows(session, kept)?;
            // Keep the ORIGINAL templated name and swap only the physical
            // table: `predict_pipeline` references the blocked pairs by their
            // templated name (`__dedupe__blocked_id_pairs`) and the pipeline
            // rewrites that to a physical one. Registering the filtered table
            // under a fresh templated name leaves the pipeline pointing at a
            // relation that no longer exists.
            let handle = dedupe_core::session::TableHandle {
                templated: blocked.templated.clone(),
                physical: kept.to_string(),
                columns: blocked.columns.clone(),
            };
            (handle, n)
        }
    };

    let pipeline =
        dedupe_core::predict::predict_pipeline(settings, &concat, tf_tables, &blocked, None)?;
    let predictions = session.materialize(&pipeline)?;
    Ok((
        predictions,
        PairsScored {
            blocked: blocked_n,
            scored: scored_n,
        },
    ))
}

struct FullMatchInput {
    table: dedupe_core::session::TableHandle,
    standard: &'static str,
}

/// Use the same widened corpus for the size preflight and actual scoring.
fn full_match_input(session: &Session, config: &Config) -> Result<FullMatchInput> {
    let (name, standard) = if config.entity_type.is_person() {
        ("int_std_records", INT_STD_RECORDS)
    } else {
        ("acct_int_std_records", ACCT_INT_STD_RECORDS)
    };
    let wide = widened_std(session, config, standard)?;
    let table = if wide == standard {
        session.register_lake_table(name, name)?
    } else {
        session.register_table(&wide, &wide)?
    };
    Ok(FullMatchInput { table, standard })
}

/// One member's FULL pass: score the whole corpus under its identity and claim
/// the whole corpus in the ledger.
///
/// Deliberately does NOT retire other models. Retirement takes the whole live
/// set and must happen exactly once per run, which is why it sits in the
/// callers: doing it here would retire the members scored earlier in the very
/// loop above — E5a's bug one level down — and it would do the same to a member
/// that already ran incrementally when a later member falls back to full.
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors.
fn score_member_full(
    session: &Session,
    input: &FullMatchInput,
    member: &EnsembleMember,
    review_low: f64,
    run_id: &str,
    scored_at: &str,
    // E5b-2d: the members declared BEFORE this one, with the thresholds their
    // edges had to clear. `None` for an `and_run` member, which scores every
    // candidate pair — the default and what every member did before cascades.
    cascade_after: Option<&[(&str, &str, f64)]>,
) -> Result<()> {
    let std_qual = input.standard;
    {
        let model = &member.model;
        let mut settings = load_model(model.settings_json)?;
        settings.retain_intermediate = true;
        let tf_tables = build_frozen_tf_tables(
            session,
            &settings,
            model.tf_csv_path,
            model.model_version,
            model.tf_snapshot_id,
        )?;
        // A term-frequency miss is SILENT by construction: the frozen TF tables
        // are the snapshot CSV filtered to `(model_version, tf_snapshot_id)`, so
        // an identity with no rows in that file yields empty tables and the pass
        // scores on without any TF adjustment — "changing a pair's score rather
        // than failing", as `matching_model/entity.yaml` warns about the same
        // join. Latent for one model, whose identity comes from the same place
        // as the file; likely for an ensemble member whose rows were never
        // appended. Refuse instead, naming the member.
        if !settings.tf_columns().is_empty()
            && tf_tables.iter().try_fold(true, |all_empty, handle| {
                Ok::<bool, anyhow::Error>(all_empty && count_rows(session, &handle.physical)? == 0)
            })?
        {
            anyhow::bail!(
                "member '{}' ({}/{}) declares term-frequency adjustments but the frozen \
                 snapshot at {} has no rows for that identity; scoring would silently drop \
                 every TF adjustment",
                member.name,
                model.model_version,
                model.tf_snapshot_id,
                model.tf_csv_path.display(),
            );
        }
        let (predictions, pairs) =
            predict_member(session, &settings, &input.table, &tf_tables, cascade_after)?;
        if pairs.scored < pairs.blocked {
            // Said out loud: the cascade's only effect is this number, so a
            // run log that does not show it gives an operator no way to tell
            // whether declaring `then_run` bought anything.
            eprintln!(
                "run {run_id}: member '{}' scored {}/{} candidate pairs ({} already \
                 matched by an earlier member)",
                member.name,
                pairs.scored,
                pairs.blocked,
                pairs.blocked - pairs.scored
            );
        }

        // A full pass recomputes every pair, so everything this model previously
        // scored is about to be superseded: deactivate it all, then let the MERGE
        // bring back whatever still clears the threshold. Without this, a score can
        // only ever be created — so a pair that drops below `review_low`, or whose
        // record was deleted from the corpus, keeps an active row forever, and
        // reconcile rebuilds its node universe from edge endpoints (see
        // `run_reconcile`), which resurrects deleted records into their old entity.
        invalidate_superseded_scores(session, model, run_id, scored_at, StaleScope::EveryActive)?;
        stage_and_upsert_scores(
            session,
            &ScorePass {
                settings: &settings,
                model,
                review_low,
                run_id,
                scored_at,
                std_qual,
                predictions: std::slice::from_ref(&predictions.physical),
            },
        )?;
        // A full pass scored the whole corpus, so the whole corpus is what it may
        // claim.
        sync_scored_ledger(session, model, run_id, scored_at, std_qual, std_qual)?;
    }
    Ok(())
}

/// The standardized relation the engine scores, widened with any declared
/// related-record features (E11a).
///
/// Returns `std_qual` itself when nothing is declared — not a view equal to it,
/// but the same string. That is what makes the determinism obligation
/// structural: a config without `features.related:` cannot produce different
/// SQL, because no SQL is produced.
///
/// The widened relation is a temp table rather than a view because the engine
/// materializes from it repeatedly (concat, then blocking, then comparison),
/// and re-running the join on each pass would pay for it three times.
fn widened_std(session: &Session, config: &Config, std_qual: &str) -> Result<String> {
    let Some(sql) = related::widen_sql(config, std_qual) else {
        return Ok(std_qual.to_string());
    };
    const WIDE: &str = "__related_std";
    session.execute_batch(&format!("drop table if exists {WIDE}"))?;
    session.execute_batch(&format!("create temp table {WIDE} as {sql}"))?;
    Ok(WIDE.to_string())
}

/// Retire the scores of every model this run is not using, so that activating a
/// new model version actually takes effect. Returns the number retired.
///
/// Scores are keyed by `(pair, model_version, tf_snapshot_id)`, so a run under a
/// new model writes NEW rows and leaves the previous model's rows `is_active`.
/// Neither edge read filters by model — `auto_merge_edges_live` (what reconcile
/// clusters from) and `active_page` (what the duplicates surface reads) both take
/// every active row — so without this the two models' verdicts are unioned,
/// silently and for good. The sharp end of that: a new model built to be
/// STRICTER could not change anything, because the old model's looser edges went
/// on merging the records.
///
/// `live` is the set of model identities this run scores with. It is one today
/// and a list because an ensemble is a list — the plural shape is the point, not
/// speculation.
fn retire_other_models(
    session: &Session,
    live: &[(&str, &str)],
    run_id: &str,
    scored_at: &str,
) -> Result<usize> {
    create_ddl_table(session, "match_scores")?;
    // Also the ledger's, because this function now prunes it as well.
    create_ddl_table(session, "scored_records")?;
    assert!(
        !live.is_empty(),
        "a run always scores with at least one model; an empty live set would \
         retire every score in the lake"
    );
    let run_id = run_id.replace('\'', "''");
    let scored_at = scored_at.replace('\'', "''");
    let rows: Vec<String> = live
        .iter()
        .map(|(mv, snap)| {
            format!(
                "('{}', '{}')",
                mv.replace('\'', "''"),
                snap.replace('\'', "''")
            )
        })
        .collect();
    for t in ["__live_models", "__retire_stamp"] {
        session.execute_batch(&format!("drop table if exists {t}"))?;
    }
    session.execute_batch(&format!(
        "create temp table __live_models as select * from (values {}) \
         as t(model_version, tf_snapshot_id)",
        rows.join(", ")
    ))?;
    session.execute_batch(&format!(
        "create temp table __retire_stamp as
         select '{run_id}' as run_id, cast('{scored_at}' as timestamp) as invalidated_at"
    ))?;
    let n = er_entities::match_score::update::retire_other_models(session.connection())?;
    // The scored-record ledger follows the scores (E5b-2b), and it happens HERE
    // rather than in a caller so the two cannot drift: once a model's scores are
    // retired they must be recomputed if it ever returns, so a ledger row saying
    // it already scored a record is a claim the incremental path would act on
    // and is false. It also keeps the reuse gate working in the other direction
    // — an ensemble narrowed from two members to one would otherwise find the
    // ledger holding an identity it is not scoring with, forever.
    er_entities::scored_record::delete::absent_from_live_models(session.connection())?;
    for t in ["__live_models", "__retire_stamp"] {
        session.execute_batch(&format!("drop table {t}"))?;
    }
    Ok(n)
}

/// Which previously-scored records a pass is about to supersede.
enum StaleScope<'a> {
    /// A full pass recomputes the whole corpus: every active score for this
    /// model identity is superseded.
    EveryActive,
    /// An incremental pass recomputes only the pairs touching these records —
    /// the new, the changed and the departed.
    Records(&'a str),
}

/// Deactivate the scores a pass is about to recompute, so that `is_active`
/// means "this is what the model currently says" rather than "this was true
/// once". Returns the number of rows deactivated.
///
/// The ordering matters: invalidate first, re-score second. A pair that still
/// clears the threshold is re-activated by the MERGE in the same pass; one that
/// no longer does, or whose endpoint has left the corpus, correctly stays
/// inactive.
fn invalidate_superseded_scores(
    session: &Session,
    model: &MatchModel,
    run_id: &str,
    scored_at: &str,
    scope: StaleScope,
) -> Result<usize> {
    // Nothing to invalidate before the first pass creates the relation.
    create_ddl_table(session, "match_scores")?;
    let run_id = run_id.replace('\'', "''");
    let scored_at = scored_at.replace('\'', "''");
    let (mv, snap) = (
        model.model_version.replace('\'', "''"),
        model.tf_snapshot_id.replace('\'', "''"),
    );
    // Both scopes stage the same shape — the record keys whose pairs are being
    // superseded — so one declared statement serves both. For a full pass that
    // is every endpoint this model has an active score for, which is exactly
    // "all of them".
    let keys = match scope {
        StaleScope::EveryActive => format!(
            "select rec_a_key as record_key from {MATCH_SCORES}
              where is_active and model_version = '{mv}' and tf_snapshot_id = '{snap}'
             union
             select rec_b_key as record_key from {MATCH_SCORES}
              where is_active and model_version = '{mv}' and tf_snapshot_id = '{snap}'"
        ),
        StaleScope::Records(sql) => sql.to_string(),
    };
    session.execute_batch("drop table if exists __match_stale")?;
    session.execute_batch(&format!(
        "create temp table __match_stale as
         select record_key,
                '{mv}' as model_version, '{snap}' as tf_snapshot_id,
                '{run_id}' as run_id, cast('{scored_at}' as timestamp) as invalidated_at
         from ({keys})"
    ))?;
    let n = er_entities::match_score::update::invalidate_stale(session.connection())?;
    session.execute_batch("drop table __match_stale")?;
    Ok(n)
}

/// Write one or more prediction tables into `match_scores` through the declared
/// MERGE: canonicalise the endpoints, keep the highest-probability row per pair,
/// threshold at `review_low`, join both endpoint content hashes, and render the
/// evidence — exactly er.matching.full's `_selected_predictions_sql` +
/// `_source_sql`.
///
/// `predictions` is a list rather than a single table because an incremental
/// pass scores in two shots (existing x delta, then delta x delta) whose results
/// are disjoint by construction: a pair's two endpoints are either both in the
/// delta or not, so no pair can appear in both and the union needs no
/// cross-table deduplication beyond the per-pair `distinct on` already here.
struct ScorePass<'a> {
    settings: &'a Settings,
    model: &'a MatchModel<'a>,
    review_low: f64,
    run_id: &'a str,
    scored_at: &'a str,
    /// The qualified standardized relation the content hashes are joined from.
    std_qual: &'a str,
    /// Physical names of the prediction tables to union.
    predictions: &'a [String],
}

fn stage_and_upsert_scores(session: &Session, pass: &ScorePass) -> Result<()> {
    let ScorePass {
        settings,
        model,
        review_low,
        run_id,
        scored_at,
        std_qual,
        predictions,
    } = *pass;
    let spec = er_schema::model::all_specs()
        .into_iter()
        .find(|s| s.name == "match_scores")
        .ok_or_else(|| anyhow::anyhow!("match_scores spec missing from S5 registry"))?;
    session.execute_batch(
        &er_schema::model::create_table_sql(&spec).map_err(|e| anyhow::anyhow!("{e}"))?,
    )?;
    if predictions.is_empty() {
        return Ok(());
    }

    let uid = &settings.unique_id_column;
    let evidence = evidence_json(settings);
    let run_id = run_id.replace('\'', "''");
    let scored_at = scored_at.replace('\'', "''");
    let (mv, snap) = (
        model.model_version.replace('\'', "''"),
        model.tf_snapshot_id.replace('\'', "''"),
    );
    let raw = predictions
        .iter()
        .map(|p| {
            format!(
                "select least(\"{uid}_l\", \"{uid}_r\") as rec_a_key,
                        greatest(\"{uid}_l\", \"{uid}_r\") as rec_b_key,
                        match_probability, {evidence} as evidence, rowid as _rid
                 from {p}
                 where \"{uid}_l\" <> \"{uid}_r\" and match_probability >= {review_low}"
            )
        })
        .collect::<Vec<_>>()
        .join("\n             union all\n             ");
    session.execute_batch(&format!(
        "create temp table __match_src as
         with scored as (
             select distinct on (rec_a_key, rec_b_key)
                    rec_a_key, rec_b_key, match_probability, evidence
             from (
             {raw}
             )
             order by rec_a_key, rec_b_key, match_probability desc, _rid
         )
         select s.rec_a_key, s.rec_b_key, s.match_probability,
                '{mv}' as model_version, '{snap}' as tf_snapshot_id,
                ra.content_hash as rec_a_content_hash, rb.content_hash as rec_b_content_hash,
                s.evidence, true as is_active,
                cast(null as timestamp) as invalidated_at, cast(null as varchar) as invalidated_run_id,
                '{run_id}' as run_id, cast('{scored_at}' as timestamp) as scored_at
         from scored s
         join {std_qual} ra on ra.record_key = s.rec_a_key
         join {std_qual} rb on rb.record_key = s.rec_b_key",
    ))?;

    // S4.3.4 single write: the declared MERGE on the logical key, over the
    // model-derived __match_src staging. A re-scored pair is rewritten in place
    // (clearing any invalidation); a new pair is inserted.
    er_entities::match_score::update::upsert_from_scored(session.connection())?;
    session.execute_batch("drop table __match_src")?;
    Ok(())
}

/// Record what this match pass scored, so the next one can tell new from
/// unchanged. Written at the END of a successful pass and never before, which is
/// what makes the ledger safe: a run that lands records and then dies while
/// scoring leaves the ledger untouched, so the next pass still treats those
/// records as unscored.
///
/// `scored` is the relation holding the records this pass actually scored, and
/// it is NOT always the whole corpus — a segment pass scores a slice. Claiming
/// the corpus would make the ledger assert that an unscored record had been
/// scored, and the next pass would believe it and never score it. The retirement
/// half compares against the whole corpus instead (`std_qual`), because what a
/// pass may claim to have scored and what still exists are two different sets.
fn sync_scored_ledger(
    session: &Session,
    model: &MatchModel,
    run_id: &str,
    scored_at: &str,
    std_qual: &str,
    scored: &str,
) -> Result<()> {
    create_ddl_table(session, "scored_records")?;
    let run_id = run_id.replace('\'', "''");
    let scored_at = scored_at.replace('\'', "''");
    let (mv, snap) = (
        model.model_version.replace('\'', "''"),
        model.tf_snapshot_id.replace('\'', "''"),
    );
    session.execute_batch("drop table if exists __scored_src")?;
    session.execute_batch("drop table if exists __scored_live")?;
    session.execute_batch(&format!(
        "create temp table __scored_src as
         select record_key, content_hash,
                '{mv}' as model_version, '{snap}' as tf_snapshot_id,
                '{run_id}' as run_id, cast('{scored_at}' as timestamp) as scored_at
         from {scored}"
    ))?;
    session.execute_batch(&format!(
        "create temp table __scored_live as select record_key from {std_qual}"
    ))?;
    er_entities::scored_record::update::upsert_from_std(session.connection())?;
    er_entities::scored_record::delete::absent_from_std(session.connection())?;
    session.execute_batch("drop table __scored_src")?;
    session.execute_batch("drop table __scored_live")?;
    Ok(())
}

/// What an incremental match pass did, for the ledger and for operators who
/// need to know whether they got the cheap path.
#[derive(Debug, Clone, serde::Serialize)]
pub struct MatchDelta {
    /// `incremental` when the two-pass path ran, `full` when the pass had to
    /// score the whole corpus (the honest answer, not the asked-for one).
    pub mode: &'static str,
    /// Records in the corpus after this pass.
    pub corpus_records: usize,
    /// Records that were new or changed — the ones whose pairs were scored.
    pub delta_records: usize,
    /// Previously-active scores deactivated because an endpoint changed or left.
    pub invalidated_scores: usize,
    /// Why the pass could not be incremental, when it could not be.
    pub full_reason: Option<String>,
    /// The predicate this pass was restricted to, when it was. The engine only
    /// ever sees the predicate; the segment NAME belongs to the layer that
    /// resolved it against the config, which is where it is logged.
    pub scope_predicate: Option<String>,
}

/// S4.3.4 match (incremental mode): score only the pairs that could have
/// changed, and reuse the rest.
///
/// The two passes are `predict_between(unchanged, delta)` and
/// `predict_within(delta)`; their union is every pair with at least one endpoint
/// in the delta. Pairs between two unchanged records are not re-scored — they
/// are already in `match_scores` and, because the model and the term-frequency
/// snapshot are both frozen, re-scoring them could only reproduce the number
/// already stored. That is what makes this equal to a full pass rather than an
/// approximation of one, and it is the half of DesignDoc §4.3.4 that was
/// specified but never built: `predict_between` / `predict_within` existed and
/// were golden-tested, and nothing in the pipeline called them.
///
/// `predict_within` over the delta is load-bearing on its own: without it, two
/// new records that match each other but nothing in the corpus would never be
/// compared, so "a batch contains a new duplicate pair" would silently resolve
/// to two entities.
///
/// The delta comes from the `scored_records` ledger, not from the ingest batch
/// id: a run that lands records and then fails before scoring them would leave
/// them looking "already ingested" to any batch-based definition, and they would
/// never be scored at all. Comparing the corpus against what was actually
/// scored cannot have that hole — and it makes a *changed* record (same key, new
/// content hash) and a *departed* one (tombstoned, so standardize drops it)
/// fall out of the same comparison.
///
/// Falls back to a full pass, saying so in [`MatchDelta::full_reason`], when
/// there is nothing to reuse: no ledger yet, or a ledger written under a
/// different model identity (whose scores are different rows in `match_scores`
/// anyway).
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors.
pub fn run_match_incremental(
    session: &Session,
    config: &Config,
    model: &MatchModel,
    review_low: f64,
    run_id: &str,
    scored_at: &str,
) -> Result<MatchDelta> {
    let live = [(model.model_version, model.tf_snapshot_id)];
    let member = EnsembleMember {
        model: MatchModel { ..*model },
        name: SOLE_MEMBER_NAME,
    };
    run_match_partial(
        session,
        config,
        &PartialPass {
            member: &member,
            live: &live,
            review_low,
            run_id,
            scored_at,
            segment: None,
        },
    )
}

/// S4.3.4 match restricted to a named segment (#54): score `segment × corpus`
/// and `segment × segment`, reuse everything else.
///
/// This is the answer to "my corpus is too big for one run" — the problem the
/// incumbent answers with a run-duration cap and the advice to split your data.
/// Splitting the *corpus* loses every cross-segment duplicate and strands the
/// records outside the slice; splitting the *work* does not. The segment is the
/// side that gets re-scored, and it is scored against the whole corpus, so no
/// pair goes unexamined and `match_scores` ends up where a full run would leave
/// it. Run each segment in turn and the corpus is covered.
///
/// The scope is widened to include anything new or changed wherever it lives.
/// That is deliberate: the alternative is to score a slice and then write a
/// ledger claiming the records outside it were scored, which the next pass would
/// believe. A pass that leaves no record unscored cannot lie in that way, and
/// the extra cost is the batch, which is the cheap part.
///
/// `predicate` is a SQL boolean over the standardized columns. It must come from
/// the published config's `segments` block, which is parsed and column-checked at
/// publish — never from a request.
///
/// # Errors
/// Propagates model-load / predict / lake DDL+MERGE errors, including an invalid
/// segment predicate (as the lake's own SQL error).
pub fn run_match_segment(
    session: &Session,
    config: &Config,
    model: &MatchModel,
    review_low: f64,
    run_id: &str,
    scored_at: &str,
    predicate: &str,
) -> Result<MatchDelta> {
    let live = [(model.model_version, model.tf_snapshot_id)];
    let member = EnsembleMember {
        model: MatchModel { ..*model },
        name: SOLE_MEMBER_NAME,
    };
    run_match_partial(
        session,
        config,
        &PartialPass {
            member: &member,
            live: &live,
            review_low,
            run_id,
            scored_at,
            segment: Some(predicate),
        },
    )
}

/// One member's incremental pass.
///
/// `model` is the member being scored; `live` is EVERY identity this run scores
/// with. The two are different for an ensemble and that difference is the whole
/// reason `live` is a parameter: retiring "everything but the model I am
/// scoring" inside a per-member loop retires the members scored earlier in that
/// same loop, which is E5a's bug reappearing one level down. Retirement is
/// idempotent, so passing the full set on every member's call is correct as
/// well as simple — the second call finds nothing left to retire.
/// One incremental pass's inputs, bundled the way [`ScorePass`] is.
struct PartialPass<'a> {
    /// The member being scored.
    member: &'a EnsembleMember<'a>,
    /// EVERY identity this run scores with. Different from `member` for an
    /// ensemble, and that difference is the whole reason this is carried
    /// separately: retiring "everything but the model I am scoring" inside a
    /// per-member loop retires the members scored earlier in that same loop,
    /// which is E5a's bug one level down. Retirement is idempotent, so passing
    /// the full set on every member's call is correct as well as simple.
    live: &'a [(&'a str, &'a str)],
    review_low: f64,
    run_id: &'a str,
    scored_at: &'a str,
    /// A SQL boolean over the standardized columns, from the published config's
    /// `segments` block — never from a request.
    segment: Option<&'a str>,
}

fn run_match_partial(session: &Session, config: &Config, pass: &PartialPass) -> Result<MatchDelta> {
    let PartialPass {
        member,
        live,
        review_low,
        run_id,
        scored_at,
        segment,
    } = *pass;
    let model = &member.model;
    debug_assert!(
        live.iter()
            .any(|(mv, snap)| *mv == model.model_version && *snap == model.tf_snapshot_id),
        "the member being scored must be in the live set, or this pass would \
         retire its own scores"
    );
    let std_qual = if config.entity_type.is_person() {
        INT_STD_RECORDS
    } else {
        ACCT_INT_STD_RECORDS
    };
    create_ddl_table(session, "scored_records")?;
    // Per-member coverage, not "the ledger holds exactly one identity" (E5b-2b).
    // The old gate was right while a pass scored with one model: a ledger
    // spanning identities meant something unaccounted-for had written it. An
    // ensemble makes a spanning ledger the NORMAL state, so the question
    // narrows to the one that was always being asked — has THIS member already
    // scored this corpus — and the delta below asks it per member too.
    let scored_rows: i64 = er_entities::scored_record::read::identities(session.connection())?
        .iter()
        .filter(|row| {
            row.model_version.as_deref() == Some(model.model_version)
                && row.tf_snapshot_id.as_deref() == Some(model.tf_snapshot_id)
        })
        .filter_map(|row| row.n)
        .sum();

    let full_reason = if scored_rows == 0 {
        Some(format!(
            "nothing has been scored yet under {}/{}",
            model.model_version, model.tf_snapshot_id
        ))
    } else {
        None
    };
    if let Some(reason) = full_reason {
        // A segment cannot help when there is nothing to reuse: the whole corpus
        // has to be scored either way, so scope it to everything rather than
        // leave the records outside the slice unscored with a ledger that says
        // otherwise.
        //
        // Retire first with the WHOLE live set, then score this one member.
        // Calling `run_match` here instead — which is what this did — routes
        // through a one-member `run_match_ensemble` whose retirement sweep
        // takes only this member's identity, so a member that falls back to
        // full would retire every OTHER member of the same ensemble. Harmless
        // when the fallback happens first (the later members rescore anyway)
        // and silent corruption when it happens last: the members already
        // scored in this run are retired and never revisited.
        let input = full_match_input(session, config)?;
        pair_budget::check(
            session,
            config,
            member.name,
            &load_model(member.model.settings_json)?,
            &input.table.physical,
            None,
        )?;
        retire_other_models(session, live, run_id, scored_at)?;
        // No cascade on a fallback: this member is scoring the whole corpus
        // precisely BECAUSE it has no usable ledger, and the members it would
        // skip past may not have scored in this run at all.
        score_member_full(session, &input, member, review_low, run_id, scored_at, None)?;
        return Ok(MatchDelta {
            mode: er_versions::MODE_FULL,
            corpus_records: count_rows(session, std_qual)?,
            delta_records: count_rows(session, std_qual)?,
            invalidated_scores: 0,
            full_reason: Some(reason),
            scope_predicate: segment.map(ToOwned::to_owned),
        });
    }

    let mut settings = load_model(model.settings_json)?;
    settings.retain_intermediate = true;

    // E11a: widen the SOURCE of both projections rather than each projection,
    // so `select s.*` picks the borrowed columns up for the delta and the kept
    // side alike. Widening only one would make the two sides of
    // `predict_between` disagree on their column set.
    let std_qual = &widened_std(session, config, std_qual)?;

    // The delta and its complement, as projections of the standardized corpus.
    // A record is in the delta when the ledger has no row claiming that exact
    // (record_key, content_hash) — which covers both "never scored" and
    // "scored, then edited" — or when a segment predicate selects it.
    let delta_std = "__inc_delta_std";
    let kept_std = "__inc_kept_std";
    for t in [delta_std, kept_std] {
        session.execute_batch(&format!("drop table if exists {t}"))?;
    }
    // The identity filter is what makes an ensemble's incremental pass correct
    // (E5b-2b). Without it a record scored by member A counts as scored for
    // member B, so B never sees it and the pair stays unscored under B forever
    // — the kind of gap that only shows up as a duplicate nobody caught.
    let (mv, snap) = (
        model.model_version.replace('\'', "''"),
        model.tf_snapshot_id.replace('\'', "''"),
    );
    let matched = format!(
        "select 1 from {SCORED_RECORDS} l
          where l.record_key = s.record_key and l.content_hash = s.content_hash
            and l.model_version = '{mv}' and l.tf_snapshot_id = '{snap}'"
    );
    // `in scope` and `not in scope` are written as negations of one expression so
    // the two sides cannot drift into overlapping or leaving a gap. A predicate
    // that is NULL for a row counts as out of scope, which `not (p)` would make
    // NULL rather than true — hence the explicit `coalesce`.
    let in_scope = match segment {
        Some(p) => format!("coalesce({p}, false)"),
        None => "false".to_string(),
    };
    session.execute_batch(&format!(
        "create table {delta_std} as
         select s.* from {std_qual} s where not exists ({matched}) or {in_scope}"
    ))?;
    session.execute_batch(&format!(
        "create table {kept_std} as
         select s.* from {std_qual} s where exists ({matched}) and not {in_scope}"
    ))?;
    let delta_records = count_rows(session, delta_std)?;
    let corpus_records = delta_records + count_rows(session, kept_std)?;

    if delta_records > 0 {
        pair_budget::check(
            session,
            config,
            member.name,
            &settings,
            delta_std,
            (corpus_records > delta_records).then_some(kept_std),
        )?;
    }

    // Every score that is about to be superseded: pairs touching a delta record,
    // and pairs touching a record the corpus no longer has at all (a tombstone
    // standardize dropped). The second half is why a deletion stops resurrecting
    // itself through reconcile's edge endpoints.
    let mut invalidated = invalidate_superseded_scores(
        session,
        model,
        run_id,
        scored_at,
        StaleScope::Records(&format!(
            "select record_key from {delta_std}
             union
             select record_key from {SCORED_RECORDS}
              where record_key not in (select record_key from {std_qual})"
        )),
    )?;
    // Other models' scores go whether or not this pass touches their pairs: they
    // are not from a model this run uses, so they must not keep clustering.
    invalidated += retire_other_models(session, live, run_id, scored_at)?;

    if delta_records > 0 {
        let tf_tables = build_frozen_tf_tables(
            session,
            &settings,
            model.tf_csv_path,
            model.model_version,
            model.tf_snapshot_id,
        )?;
        let delta = session.register_table(delta_std, delta_std)?;
        let delta_concat = dedupe_core::predict::materialize_concat(session, &delta)?;
        let mut predictions = Vec::new();
        // Pass 1 — new/changed against the rest of the corpus. Skipped when the
        // whole corpus is the delta, since there is no other side to join to and
        // a cross join against nothing is an empty table either way.
        if corpus_records > delta_records {
            let kept = session.register_table(kept_std, kept_std)?;
            let kept_concat = dedupe_core::predict::materialize_concat(session, &kept)?;
            let between = dedupe_core::incremental::predict_between(
                session,
                &settings,
                &kept_concat,
                &delta_concat,
                &tf_tables,
                None,
            )?;
            predictions.push(between.physical.clone());
        }
        // Pass 2 — new/changed against each other.
        let within = dedupe_core::incremental::predict_within(
            session,
            &settings,
            &delta_concat,
            &tf_tables,
            None,
        )?;
        predictions.push(within.physical.clone());

        stage_and_upsert_scores(
            session,
            &ScorePass {
                settings: &settings,
                model,
                review_low,
                run_id,
                scored_at,
                std_qual,
                predictions: &predictions,
            },
        )?;
    }

    // The ledger earns rows for the delta only — the records this pass actually
    // scored. Claiming the whole corpus would be harmless for an ordinary
    // incremental pass (the rest already have matching rows) but a lie for a
    // segment pass, and the next pass would act on it.
    sync_scored_ledger(session, model, run_id, scored_at, std_qual, delta_std)?;
    for t in [delta_std, kept_std] {
        session.execute_batch(&format!("drop table if exists {t}"))?;
    }
    Ok(MatchDelta {
        mode: er_versions::MODE_INCREMENTAL,
        corpus_records,
        delta_records,
        invalidated_scores: invalidated,
        full_reason: None,
        scope_predicate: segment.map(ToOwned::to_owned),
    })
}

/// `count(*)` over a relation, for the delta report.
fn count_rows(session: &Session, relation: &str) -> Result<usize> {
    let rows = session.query_scratch_strings(&format!("select count(*) from {relation}"))?;
    Ok(rows
        .first()
        .and_then(|r| r.first())
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0))
}

/// One candidate pair from a score-only preview: canonical endpoints, the
/// probability the committed model gives them, and the evidence waterfall JSON.
pub struct PreviewPair {
    pub rec_a_key: String,
    pub rec_b_key: String,
    pub match_probability: f64,
    pub evidence: String,
}

/// The result of a read-only match preview (S4.3 score-only mode, frontend §7.16):
/// the pairs the committed model scores at/above `review_low`, bucketed by the
/// config thresholds, plus a capped sample carrying the evidence waterfall.
pub struct MatchPreview {
    pub total: usize,
    pub would_auto_merge: usize,
    pub would_review: usize,
    pub sample: Vec<PreviewPair>,
}

/// Score `int_std_records` with the frozen model EXACTLY as `run_match` does, but
/// WITHOUT committing anything: no `match_scores` DDL, no MERGE, no
/// reconcile/golden. The scored pairs live only in a session-local temp table
/// that is dropped before return, so nothing reaches the lake catalog and no
/// determinism-contract artifact (`config_hash` / `content_hash` / golden
/// fixtures) is touched — this is a pure read. Pairs are canonicalised,
/// top-probability-per-pair, thresholded at `review_low`; `would_auto_merge`
/// counts probability >= `auto_merge`, `would_review` the `[review_low,
/// auto_merge)` band; `sample` is the top `sample_limit` pairs by probability
/// with the evidence waterfall.
///
/// # Errors
/// Propagates model-load / predict / lake query errors.
pub fn preview_match(
    session: &Session,
    config: &Config,
    model: &MatchModel,
    review_low: f64,
    auto_merge: f64,
    sample_limit: usize,
) -> Result<MatchPreview> {
    let mut settings = load_model(model.settings_json)?;
    settings.retain_intermediate = true;

    let corpus = std_corpus(config);
    let input = session.register_lake_table(corpus, corpus)?;
    let tf_tables = build_frozen_tf_tables(
        session,
        &settings,
        model.tf_csv_path,
        model.model_version,
        model.tf_snapshot_id,
    )?;
    let predictions = run_predict_with_tf(session, &settings, &input, &tf_tables, None)?;

    let uid = &settings.unique_id_column;
    let evidence = evidence_json(&settings);
    // The same canonical top-per-pair selection `run_match` commits, minus the
    // content-hash joins and the committed CREATE/MERGE. A session-local TEMP
    // table (never the lake catalog), dropped below — nothing is committed.
    session.execute_batch(&format!(
        "create temp table __preview_src as
         with scored as (
             select distinct on (rec_a_key, rec_b_key)
                    rec_a_key, rec_b_key, match_probability, evidence
             from (
                 select least(\"{uid}_l\", \"{uid}_r\") as rec_a_key,
                        greatest(\"{uid}_l\", \"{uid}_r\") as rec_b_key,
                        match_probability, {evidence} as evidence, rowid as _rid
                 from {preds}
                 where \"{uid}_l\" <> \"{uid}_r\" and match_probability >= {review_low}
             )
             order by rec_a_key, rec_b_key, match_probability desc, _rid
         )
         select * from scored",
        preds = predictions.physical,
    ))?;

    let counts = session.query_scratch_strings(&format!(
        "select count(*), \
                count(*) filter (where match_probability >= {auto_merge}), \
                count(*) filter (where match_probability >= {review_low} and match_probability < {auto_merge}) \
         from __preview_src"
    ))?;
    let row = counts
        .first()
        .ok_or_else(|| anyhow::anyhow!("preview counts returned no row"))?;
    let total = row[0].parse::<usize>().unwrap_or(0);
    let would_auto_merge = row[1].parse::<usize>().unwrap_or(0);
    let would_review = row[2].parse::<usize>().unwrap_or(0);

    let sample = session
        .query_scratch_strings(&format!(
            "select rec_a_key, rec_b_key, match_probability, evidence from __preview_src \
             order by match_probability desc, rec_a_key, rec_b_key limit {sample_limit}"
        ))?
        .into_iter()
        .map(|r| PreviewPair {
            rec_a_key: r[0].clone(),
            rec_b_key: r[1].clone(),
            match_probability: r[2].parse::<f64>().unwrap_or(0.0),
            evidence: r[3].clone(),
        })
        .collect();

    session.execute_batch("drop table __preview_src")?;
    Ok(MatchPreview {
        total,
        would_auto_merge,
        would_review,
        sample,
    })
}

/// SQL single-quoted literal escape.
fn esc(s: &str) -> String {
    s.replace('\'', "''")
}

/// Create a DDL-owned S5 relation in the lake (idempotent `CREATE TABLE IF NOT
/// EXISTS` from the er-schema registry).
fn create_ddl_table(session: &Session, name: &str) -> Result<()> {
    let spec = er_schema::model::all_specs()
        .into_iter()
        .find(|s| s.name == name)
        .ok_or_else(|| anyhow::anyhow!("{name} spec missing from S5 registry"))?;
    session.execute_batch(
        &er_schema::model::create_table_sql(&spec).map_err(|e| anyhow::anyhow!("{e}"))?,
    )?;
    Ok(())
}

/// Record the `runs` row at the start of a run (status `running`): the run
/// ledger the read API's `GET /runs` surfaces. `started_at` is the run's logical
/// timestamp; `code_version` is this crate's version.
///
/// The mode written is the mode the run is actually executing, which is why it
/// comes from `inputs` rather than being hardcoded: this used to write `"full"`
/// for every run, including incremental ones, so the ledger could not be used to
/// tell them apart.
///
/// # Errors
/// Propagates lake DDL / insert errors.
pub fn write_run_start(session: &Session, config: &Config, inputs: &PipelineInputs) -> Result<()> {
    // Routed through `ensemble_identity` rather than reading the fields
    // directly, so the rule for what the ledger records lives in one place and
    // the one-member case cannot drift from the N-member case.
    let (model_version, tf_snapshot_id) = ensemble_identity(&[EnsembleMember {
        model: MatchModel { ..*inputs.model },
        name: SOLE_MEMBER_NAME,
    }]);
    // A single-model run resolves to `None` unless its one `models:` entry
    // carries a threshold of its own, which is the only way a one-member
    // ensemble differs from the corpus-wide number.
    let resolved = resolve_ensemble(
        config,
        &[EnsembleMember {
            model: MatchModel { ..*inputs.model },
            name: SOLE_MEMBER_NAME,
        }],
    );
    let resolved_json = resolved.map(|r| serde_json::to_string(&r).unwrap_or_default());
    write_run_row(
        session,
        config,
        inputs.run_id,
        inputs.run_at,
        inputs.mode,
        &model_version,
        &tf_snapshot_id,
        Some(&lexicon_fingerprint(inputs.lexicon)),
        Some(&ignore_words_fingerprint(inputs.ignore_words)),
        inputs.rebuild_reason,
        resolved_json.as_deref(),
    )
}

/// The lexicon's contribution to the run fingerprint. A change here changes
/// which names are treated as variants of each other, so a corpus scored under
/// one lexicon cannot be incrementally extended under another.
fn lexicon_fingerprint(pairs: &[(String, String)]) -> String {
    er_std::lexicon::lexicon_hash(pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())))
}

/// The ignore-words dictionary's contribution to the run fingerprint, for the
/// same reason the lexicon has one: a change here changes what standardized
/// values the corpus carries, so a corpus standardized under one dictionary
/// cannot be incrementally extended under another.
fn ignore_words_fingerprint(rows: &[(String, String)]) -> String {
    er_std::ignore_words::ignore_words_hash(rows.iter().map(|(w, d)| (w.as_str(), d.as_str())))
}

/// The five `runs` columns the drift guard compares, read from the last
/// SUCCEEDED run. `None` when nothing has succeeded yet (the first run is never
/// guarded).
///
/// # Errors
/// Propagates the lake read error; a missing `runs` table reads as `None`.
pub fn prior_fingerprint(session: &Session) -> Result<Option<er_versions::RunFingerprint>> {
    let rows = match er_entities::run::read::latest_fingerprint(session.connection()) {
        Ok(rows) => rows,
        Err(e) if is_missing_table(&e.to_string(), "runs") => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    Ok(rows
        .into_iter()
        .next()
        .map(|r| er_versions::RunFingerprint {
            config_hash: r.config_hash,
            model_version: r.model_version,
            std_version: r.std_version,
            survivorship_version: r.survivorship_version,
            lexicon_hash: r.lexicon_hash,
            ignore_words_hash: r.ignore_words_hash,
        }))
}

/// The fingerprint this run would carry, for comparison against
/// [`prior_fingerprint`].
#[must_use]
pub fn current_fingerprint(
    config: &Config,
    model_version: &str,
    lexicon: &[(String, String)],
    ignore_words: &[(String, String)],
) -> er_versions::RunFingerprint {
    er_versions::RunFingerprint {
        config_hash: er_config::config_hash(config),
        model_version: Some(model_version.to_string()),
        std_version: config.versions.std_version.clone(),
        survivorship_version: config.versions.survivorship_version.clone(),
        lexicon_hash: Some(lexicon_fingerprint(lexicon)),
        ignore_words_hash: Some(ignore_words_fingerprint(ignore_words)),
    }
}

/// This run's resolved ensemble, if it recorded one.
///
/// Read from the RUN rather than the config, because the thresholds that
/// decided an edge have to be the ones that were applied when it was scored —
/// a correction pass re-clusters a previous run's scores, and today's config
/// may say something else entirely.
fn run_member_thresholds(session: &Session, run_id: &str) -> Result<Option<Vec<ResolvedMember>>> {
    // `run_reconcile` is called directly by tests and by the correction pass in
    // sessions where no run row has been written, so the ledger may not exist
    // yet. Create-if-absent rather than tolerate-the-error, which is the idiom
    // every other read here uses: an error swallowed as "no ensemble" would
    // silently take the model-blind path.
    create_ddl_table(session, "runs")?;
    let rows = er_entities::run::read::by_id(session.connection(), run_id)?;
    let Some(raw) = rows.into_iter().next().and_then(|r| r.resolved_ensemble) else {
        return Ok(None);
    };
    let members: Vec<ResolvedMember> = serde_json::from_value(raw)?;
    Ok((!members.is_empty()).then_some(members))
}

/// One member of a run's ensemble, resolved: which model scored, and the
/// threshold its edges had to clear (E5b-2c).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ResolvedMember {
    pub name: String,
    pub model_version: String,
    pub tf_snapshot_id: String,
    pub threshold: f64,
}

/// The ensemble a run scored with, resolved against the config, or `None` when
/// every member uses the corpus-wide threshold.
///
/// `None` is not "no ensemble" — a two-member ensemble whose members both use
/// `thresholds.auto_merge` resolves to `None` too, because then the per-model
/// read would answer exactly what the model-blind one already answers. Writing
/// a row anyway would make the clustering path depend on a column whose value
/// could not change the outcome, which is a second code path to keep correct
/// for nothing.
#[must_use]
pub fn resolve_ensemble(
    config: &Config,
    members: &[EnsembleMember],
) -> Option<Vec<ResolvedMember>> {
    let auto_merge = config.thresholds.auto_merge;
    // Shared with the cascade rather than duplicated: skipping pairs at one
    // threshold while clustering used another would skip work on the strength
    // of a decision nothing else made.
    let thresholds = member_thresholds(config, members);
    if thresholds
        .iter()
        .all(|t| (*t - auto_merge).abs() < f64::EPSILON)
    {
        return None;
    }
    Some(
        members
            .iter()
            .zip(thresholds)
            .map(|(member, threshold)| ResolvedMember {
                name: member.name.to_string(),
                model_version: member.model.model_version.to_string(),
                tf_snapshot_id: member.model.tf_snapshot_id.to_string(),
                threshold,
            })
            .collect(),
    )
}

/// Insert one `running` row into the `runs` ledger with the given `mode` and the
/// model identity the run scored against. `code_version` is this crate's version.
#[allow(clippy::too_many_arguments)]
fn write_run_row(
    session: &Session,
    config: &Config,
    run_id: &str,
    started_at: &str,
    mode: &str,
    model_version: &str,
    tf_snapshot_id: &str,
    lexicon_hash: Option<&str>,
    ignore_words_hash: Option<&str>,
    rebuild_reason: Option<&str>,
    // The ensemble this run scored with, resolved to concrete identities and
    // thresholds (E5b-2c). `None` for a single-model run, which is every run
    // whose config declares no `models:` — so the existing clustering path is
    // untouched rather than equal by coincidence.
    resolved_ensemble: Option<&str>,
) -> Result<()> {
    create_ddl_table(session, "runs")?;
    er_entities::run::create::start(
        session.connection(),
        run_id,
        &config.tenant,
        mode,
        started_at,
        &er_config::config_hash(config),
        model_version,
        tf_snapshot_id,
        resolved_ensemble,
        &config.versions.std_version,
        &config.versions.survivorship_version,
        lexicon_hash,
        ignore_words_hash,
        env!("CARGO_PKG_VERSION"),
        rebuild_reason,
    )?;
    Ok(())
}

/// Write this source's `ingest_batches` receipt row (S4.1): the
/// new/changed/unchanged/tombstone/resurrected breakdown the read API's
/// `GET /imports` surfaces, computed by [`er_ingest::landing::batch_receipt`]
/// against the source's prior landed state. The receipt's `ingest_batch_id`
/// (its primary key) is `{run_id}:{source}` so each source in a run gets a
/// distinct row, while `raw_records` keeps the plain `run_id` batch id the
/// receipt query scopes on. `path` is the delivery's drop path — the source
/// name in this in-process seam; the real dispatcher supplies the object path.
///
/// # Errors
/// Propagates the receipt query / lake DDL+insert errors.
pub fn write_ingest_batch(
    session: &Session,
    run_id: &str,
    source: &str,
    path: &str,
    full_refresh: bool,
    created_at: &str,
) -> Result<()> {
    let r = er_ingest::landing::batch_receipt(session, source, run_id)?;
    create_ddl_table(session, "ingest_batches")?;
    er_entities::ingest_batch::create::receipt(
        session.connection(),
        &format!("{run_id}:{source}"),
        run_id,
        source,
        path,
        r.new,
        r.changed,
        r.unchanged,
        r.tombstone,
        r.resurrected,
        full_refresh,
        created_at,
    )?;
    Ok(())
}

/// Close the `runs` row on success: status `succeeded`, `ended_at` stamped,
/// and `snapshot_end` set to the lake snapshot holding the run's results.
///
/// Every stage commits on its own, so at `finish` the latest snapshot IS the
/// one the run's results were last written in. It is read here, before this
/// update commits a snapshot of its own; reading the results at either version
/// gives the same rows, and the earlier one is the one the results produced.
/// That number is what lets a customer read "run R's results" after a newer
/// run has moved the lake (#1229).
///
/// Returns that snapshot, so the caller can announce it (#1232).
///
/// # Errors
/// Propagates the lake read or update error.
pub fn write_run_end(session: &Session, run_id: &str, ended_at: &str) -> Result<i64> {
    let snapshot = session.latest_snapshot_version()?;
    er_entities::run::update::finish(session.connection(), ended_at, snapshot, run_id)?;
    Ok(snapshot)
}

/// Capture this run's resolution metrics, so the dashboard can show a TREND.
///
/// Every dashboard number has always been computed live from the lake, which
/// means it can say what is true now and nothing about whether that is better
/// or worse than last week — and "is the duplicate rate going up" is the
/// question an operator actually has. Nothing was ever retained to answer it.
///
/// Counted in ONE query per family rather than many, because a snapshot assembled
/// from several independent reads of a live lake can describe a corpus that never
/// existed at any instant.
///
/// Deliberately counts duplicate RECORDS as well as groups: counting only groups
/// calls a five-record cluster and a two-record cluster the same amount of
/// duplication, which is how a worsening corpus can look flat.
///
/// Best-effort by design — a metrics failure must not fail a run whose results
/// are already written. It returns the error so a caller can log it, and
/// `run_all` does exactly that.
///
/// # Errors
/// Propagates the lake read/write errors.
pub fn write_metric_snapshot(
    session: &Session,
    config: &Config,
    run_id: &str,
    captured_at: &str,
) -> Result<()> {
    create_ddl_table(session, "metric_snapshots")?;
    let std_qual = if config.entity_type.is_person() {
        INT_STD_RECORDS
    } else {
        ACCT_INT_STD_RECORDS
    };
    let auto_merge = config.thresholds.auto_merge;
    let review_low = config.thresholds.review_low;
    let run = run_id.replace('\'', "''");
    let at = captured_at.replace('\'', "''");

    session.execute_batch("drop table if exists __metric_src")?;
    session.execute_batch(&format!(
        "create temp table __metric_src as
         with groups as (
             select entity_id, count(*) as members
             from {ENTITY_MEMBERSHIP}
             group by entity_id
         )
         select
             '{run}' as run_id,
             cast('{at}' as timestamp) as captured_at,
             (select count(*) from {std_qual}) as records,
             (select count(*) from groups) as entities,
             -- Records IN a multi-member group, not the group count.
             coalesce((select sum(members) from groups where members > 1), 0) as duplicate_records,
             (select count(*) from groups where members > 1) as duplicate_groups,
             coalesce((select max(members) from groups), 0) as largest_group,
             (select count(*) from {REVIEW_QUEUE} where status = 'open') as review_backlog,
             (select count(*) from {MATCH_SCORES}
               where is_active and match_probability >= {auto_merge}) as auto_merge_pairs,
             (select count(*) from {MATCH_SCORES}
               where is_active and match_probability >= {review_low}
                 and match_probability < {auto_merge}) as review_band_pairs"
    ))?;
    er_entities::metric_snapshot::create::upsert(session.connection())?;
    session.execute_batch("drop table __metric_src")?;

    // Per-source attribution (O7b-2), written from the SAME group computation
    // in the same call. The corpus-wide rate says a tenant has a problem; it
    // does not say where the problem comes from, and the answer is nearly
    // always one feed.
    //
    // Assembled in one query for the reason O7a established: a snapshot built
    // from several independent reads can describe a corpus that never existed.
    // The per-source rows and the corpus-wide row therefore share one `groups`
    // CTE and one `captured_at`, so their totals cannot disagree.
    create_ddl_table(session, "metric_snapshot_sources")?;
    session.execute_batch("drop table if exists __metric_source_src")?;
    session.execute_batch(&format!(
        "create temp table __metric_source_src as
         with groups as (
             select entity_id, count(*) as members
             from {ENTITY_MEMBERSHIP}
             group by entity_id
         )
         select
             '{run}' as run_id,
             m.source_system,
             cast('{at}' as timestamp) as captured_at,
             count(*) as records,
             -- By RECORD, like the corpus-wide figure: counting groups calls a
             -- five-record cluster and a pair the same amount of duplication.
             count(*) filter (where g.members > 1) as duplicate_records,
             -- A source can account for few duplicate records while TOUCHING
             -- many groups, which is the signature of a feed that adds one bad
             -- row to everything rather than one bad batch.
             count(distinct case when g.members > 1 then m.entity_id end)
                 as contributed_groups
         from {ENTITY_MEMBERSHIP} m
         join groups g on g.entity_id = m.entity_id
         group by m.source_system"
    ))?;
    er_entities::metric_snapshot_source::create::upsert(session.connection())?;
    session.execute_batch("drop table __metric_source_src")?;
    Ok(())
}

/// Score every record for data quality, when the config asks for it.
///
/// Three dimensions, kept separately because they fail independently and a
/// single number tells an operator nothing about what to fix: a record can be
/// COMPLETE and wrong, VALID and nearly empty, or both and five years stale.
///
/// The judgement that makes the score mean something is what happens when a
/// dimension does not APPLY:
///
/// * **Validity** is measured over the validatable fields that are PRESENT. A
///   record with no email is already penalised for that by completeness;
///   scoring its validity zero as well penalises the same absence twice and
///   makes "fill in the blanks" look like it improves validity. A record with
///   none of them scores NULL and is averaged over the other dimensions rather
///   than handed a zero it did not earn.
/// * **Freshness** is NULL when the source carries no timestamp, because
///   unknown age is not the same as old. A source that simply does not publish
///   `updated_at` would otherwise drag every one of its records to the bottom
///   of the work queue.
///
/// `email_valid` / `phone_valid` are not recomputed here — standardize already
/// decided, and a second opinion that could disagree would be a bug with two
/// plausible answers.
///
/// A config with no `data_quality` block writes nothing, so the table's absence
/// is a byte-exact no-op. Returns whether it scored anything.
///
/// # Errors
/// Propagates the lake read/write errors, and refuses weights that sum to zero
/// (which would define no score at all rather than a default one).
pub fn write_record_quality(
    session: &Session,
    config: &Config,
    run_id: &str,
    scored_at: &str,
) -> Result<bool> {
    let dq = &config.data_quality;
    if dq.is_unset() {
        return Ok(false);
    }
    let std_qual = if config.entity_type.is_person() {
        INT_STD_RECORDS
    } else {
        ACCT_INT_STD_RECORDS
    };
    create_ddl_table(session, "record_qualities")?;

    let total_weight: f64 = dq.completeness.values().sum();
    anyhow::ensure!(
        total_weight > 0.0,
        "data_quality.completeness weights sum to {total_weight}, which defines no score"
    );
    // A whitespace-only value is absent: standardize trims, so anything left
    // that is empty really is empty.
    let present: Vec<String> = dq
        .completeness
        .iter()
        .map(|(column, weight)| {
            format!(
                "case when \"{column}\" is not null and length(trim(cast(\"{column}\" as varchar))) > 0 then {weight} else 0.0 end"
            )
        })
        .collect();

    let validatable = [("email", "email_valid"), ("phone_e164", "phone_valid")];
    let judged: Vec<String> = validatable
        .iter()
        .map(|(value, flag)| {
            format!(
                "case when \"{value}\" is not null and \"{flag}\" is not null then 1.0 else 0.0 end"
            )
        })
        .collect();
    let passed: Vec<String> = validatable
        .iter()
        .map(|(value, flag)| {
            format!("case when \"{value}\" is not null and \"{flag}\" then 1.0 else 0.0 end")
        })
        .collect();

    let (wc, wv, wf) = (
        dq.weights.completeness,
        dq.weights.validity,
        dq.weights.freshness,
    );
    let fresh = dq.fresh_days.max(0);
    let stale = dq.stale_days.max(fresh + 1);
    let run = run_id.replace('\'', "''");
    let at = scored_at.replace('\'', "''");

    session.execute_batch("drop table if exists __quality_src")?;
    session.execute_batch(&format!(
        "create temp table __quality_src as
         with dims as (
             select
                 record_key,
                 ({present}) / {total_weight} as completeness,
                 case when ({judged_sum}) > 0 then ({passed_sum}) / ({judged_sum}) end as validity,
                 case
                   when updated_at_source is null then null
                   else greatest(0.0, least(1.0,
                     (cast({stale} as double)
                        - date_diff('day', updated_at_source, cast('{at}' as timestamp)))
                     / cast({span} as double)))
                 end as freshness
             from {std_qual}
         )
         select
             record_key,
             completeness,
             validity,
             freshness,
             -- Weighted mean over the dimensions that APPLY: a NULL dimension
             -- leaves both the numerator term and its weight out, rather than
             -- being scored zero.
             100.0 * (
                 {wc} * completeness
                 + coalesce({wv} * validity, 0.0)
                 + coalesce({wf} * freshness, 0.0)
             ) / (
                 {wc}
                 + case when validity is null then 0.0 else {wv} end
                 + case when freshness is null then 0.0 else {wf} end
             ) as score,
             '{run}' as run_id,
             cast('{at}' as timestamp) as scored_at
         from dims",
        present = present.join(" + "),
        judged_sum = judged.join(" + "),
        passed_sum = passed.join(" + "),
        span = (stale - fresh).max(1),
    ))?;
    er_entities::record_quality::create::upsert(session.connection())?;
    er_entities::record_quality::delete::absent_from_std(session.connection())?;
    session.execute_batch("drop table __quality_src")?;
    Ok(true)
}

/// What a set of cleanse rules would do to a sample of the corpus, before
/// anyone publishes them.
///
/// Reads `raw_records` — the landed values, not the standardized ones — because
/// that is what the rules actually operate on. Previewing against
/// `int_std_records` would show the effect of a rule on a value the
/// normalizers had already rewritten, which is the wrong question and would
/// quietly mislead whoever is authoring the rule.
///
/// Writes nothing.
///
/// # Errors
/// Propagates the lake query error, and refuses an attribute the config's
/// sources do not map.
pub fn preview_transform(
    session: &Session,
    config: &Config,
    attribute: &str,
    rules: &[er_config::TransformRule],
    limit: usize,
) -> Result<Vec<(String, String, String)>> {
    let Some((source, spec)) = config
        .sources
        .iter()
        .find(|(_, spec)| spec.columns.contains_key(attribute))
    else {
        anyhow::bail!("no source maps the attribute {attribute:?}");
    };
    let column = &spec.columns[attribute];
    let before = format!(
        "json_extract_string(payload, '$.{}')",
        column.replace('\'', "''")
    );
    let after = rules.iter().fold(before.clone(), |acc, rule| {
        rule.apply_sql_with_dictionaries(&acc, &config.replacement_dictionaries)
    });
    // Only rows the rules actually CHANGE: a preview padded with unaffected
    // values makes a rule look inert, and the whole point is to see the effect.
    let rows = session.query_scratch_strings(&format!(
        "select record_key, coalesce({before}, ''), coalesce({after}, '')
         from (
             select source_system || ':' || source_record_id as record_key, payload
             from {RAW_RECORDS}
             where source_system = '{src}'
         )
         where coalesce({before}, '') <> coalesce({after}, '')
         order by record_key
         limit {limit}",
        src = source.replace('\'', "''"),
    ))?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let mut it = r.into_iter();
            Some((it.next()?, it.next()?, it.next()?))
        })
        .collect())
}

/// The 11 overridable PERSON golden columns (er-golden SCALAR + ADDRESS).
pub const PERSON_OVERRIDABLE_GOLDEN_ATTRS: [&str; 11] = [
    "given_name",
    "family_name",
    "email",
    "phone_e164",
    "birth_date",
    "addr_number",
    "addr_street",
    "addr_unit",
    "addr_city",
    "addr_region",
    "addr_postal",
];

/// The 7 overridable ACCOUNT golden columns: every `acct_golden_records` value
/// column (#1370).
pub const ACCT_OVERRIDABLE_GOLDEN_ATTRS: [&str; 7] = [
    "company_name",
    "domain",
    "phone_e164",
    "addr_street",
    "addr_city",
    "addr_region",
    "addr_postal",
];

/// The golden columns a steward may override on a lake of this entity type.
#[must_use]
pub fn overridable_golden_attrs(entity_type: er_config::EntityType) -> &'static [&'static str] {
    if entity_type.is_person() {
        &PERSON_OVERRIDABLE_GOLDEN_ATTRS
    } else {
        &ACCT_OVERRIDABLE_GOLDEN_ATTRS
    }
}

/// Whether either entity type can override `attribute`: the drain's check. The
/// API already refused an attribute the dataset's type does not have, and an
/// assembly applies only its own type's columns.
fn is_overridable_golden_attr(attribute: &str) -> bool {
    PERSON_OVERRIDABLE_GOLDEN_ATTRS.contains(&attribute)
        || ACCT_OVERRIDABLE_GOLDEN_ATTRS.contains(&attribute)
}

/// Apply one drained steward action to the lake (the control plane's
/// `staged_steward_actions`, dispatched when the org's writer lock is free):
///   - `add_assertion` → insert an active assertion on the canonicalized pair
///     (its `assertion_id` is the staged `action_id`, deterministic + stable);
///   - `retract_assertion` → deactivate the named assertion;
///   - `resolve_review` → set the review's status/resolver, and for
///     `match`/`no_match` derive an `always`/`never` assertion from the review's
///     pair so the next reconcile enforces it.
///
/// This records the intent in the lake; ENFORCEMENT (an assertion re-biasing the
/// clustering) happens on the next [`run_reconcile`], which loads the active
/// assertions and force-merges `always` / cuts `never` over the lake graph.
///
/// # Errors
/// Propagates lake DDL / write errors.
pub fn apply_staged_action(
    session: &Session,
    action_id: &str,
    action: &serde_json::Value,
    applied_at: &str,
) -> Result<()> {
    apply_staged_action_labeled(session, action_id, action, applied_at).map(|_| ())
}

/// A training label a steward's decision implies (E10b-2).
///
/// A resolution is the strongest signal a model can get — a person looked at the
/// pair and said. `pair_label.origin` has declared `reviewer` as an accepted
/// value since E10b and nothing ever wrote one, so the labels API counted a
/// bucket that could not fill.
pub struct DerivedLabel {
    /// Canonical pair order (lower key first), matching how E10b stores labels:
    /// a label on the other ordering describes a pair nothing ever scored.
    pub rec_a_key: String,
    pub rec_b_key: String,
    /// `match` or `no_match`. A DISMISSAL yields no label at all — "not worth
    /// my time" is not a verdict about whether the pair is the same person, and
    /// training on it would teach the model that uncertain pairs are negatives.
    pub verdict: &'static str,
}

/// [`apply_staged_action`], additionally returning the training labels the
/// action implies — empty for every action type except a `resolve_review` that
/// carried a verdict.
///
/// Separate entry point rather than a changed signature because the labels go
/// to POSTGRES, which this function cannot reach: it holds the lake session and
/// runs on the blocking half. The dispatcher's async half owns the upsert, and
/// every other caller (the pg test tiers) wants the plain `Result<()>`.
///
/// # Errors
/// Propagates lake DDL / write errors.
pub fn apply_staged_action_labeled(
    session: &Session,
    action_id: &str,
    action: &serde_json::Value,
    applied_at: &str,
) -> Result<Vec<DerivedLabel>> {
    let mut labels = Vec::new();
    let field = |k: &str| {
        action
            .get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
    };
    match action.get("type").and_then(serde_json::Value::as_str) {
        Some("add_assertion") => {
            create_ddl_table(session, "assertions")?;
            let (a, b) = (field("a"), field("b"));
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            let note = action.get("note").and_then(serde_json::Value::as_str);
            er_entities::assertion::create::add(
                session.connection(),
                action_id,
                lo,
                hi,
                field("kind"),
                field("created_by"),
                applied_at,
                note,
            )?;
        }
        Some("retract_assertion") => {
            create_ddl_table(session, "assertions")?;
            er_entities::assertion::update::retract(
                session.connection(),
                applied_at,
                field("assertion_id"),
            )?;
        }
        Some("resolve_review") => {
            let review_id = field("review_id");
            let resolution = field("resolution");
            let status = match resolution {
                "match" => "resolved_match",
                "no_match" => "resolved_no_match",
                _ => "dismissed",
            };
            er_entities::review::update::resolve(
                session.connection(),
                status,
                applied_at,
                review_id,
            )?;
            // match/no_match leave an always/never assertion on the review's pair.
            if let Some(kind) = match resolution {
                "match" => Some("always"),
                "no_match" => Some("never"),
                _ => None,
            } {
                create_ddl_table(session, "assertions")?;
                er_entities::assertion::create::from_review(
                    session.connection(),
                    action_id,
                    kind,
                    applied_at,
                    review_id,
                )?;
                // The same verdict, as a training label. Read live from the
                // review the assertion was derived from, so the label and the
                // assertion cannot disagree about which pair was judged.
                // (`from_review` cannot return it: the framework refuses
                // RETURNING on a lake write.)
                for row in er_entities::review::read::pair_live(session.connection(), review_id)? {
                    if let (Some(a), Some(b)) = (row.rec_a_key, row.rec_b_key) {
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        labels.push(DerivedLabel {
                            rec_a_key: lo,
                            rec_b_key: hi,
                            verdict: if kind == "always" {
                                "match"
                            } else {
                                "no_match"
                            },
                        });
                    }
                }
            }
        }
        // Undoing a decision (#1655): the review goes back to `open`, as the
        // run left it. Staged beside a `retract_assertion` of the assertion
        // the decision wrote, so the pair is a question again rather than a
        // rule — and the correction pass that applies both re-clusters it.
        Some("reopen_review") => {
            er_entities::review::update::reopen(
                session.connection(),
                applied_at,
                field("review_id"),
            )?;
        }
        // Mass-update: set (override_field) or clear (clear_field) one golden
        // field for one entity. Latest-wins per (entity_id, attribute); the
        // override is applied over golden_records on the next assemble.
        Some(kind @ ("override_field" | "clear_field")) => {
            create_ddl_table(session, "golden_overrides")?;
            let entity_id = field("entity_id");
            let attribute = field("attribute");
            if !entity_id.is_empty() && is_overridable_golden_attr(attribute) {
                let value = if kind == "clear_field" {
                    None
                } else {
                    action.get("value").and_then(serde_json::Value::as_str)
                };
                er_entities::golden_override::delete::clear(
                    session.connection(),
                    entity_id,
                    attribute,
                )?;
                er_entities::golden_override::create::set(
                    session.connection(),
                    entity_id,
                    attribute,
                    value,
                    field("created_by"),
                    applied_at,
                    action_id,
                )?;
            }
        }
        // The review merge dialog's override (S2.8): set (or, with no value,
        // clear) one golden field keyed by RECORD — the merge's entity id is
        // minted at reconcile, so the dialog pins values against the chosen
        // master record and the assemble-time UPDATEs resolve the record to
        // its current entity through entity_membership. Latest-wins per
        // (record_key, attribute).
        Some("override_field_by_record") => {
            create_ddl_table(session, "golden_record_overrides")?;
            let record_key = field("record_key");
            let attribute = field("attribute");
            if !record_key.is_empty() && is_overridable_golden_attr(attribute) {
                let value = action.get("value").and_then(serde_json::Value::as_str);
                er_entities::golden_record_override::delete::clear(
                    session.connection(),
                    record_key,
                    attribute,
                )?;
                er_entities::golden_record_override::create::set(
                    session.connection(),
                    record_key,
                    attribute,
                    value,
                    field("created_by"),
                    applied_at,
                    action_id,
                )?;
            }
        }
        // Protect/suppress/delete a record (PR 1.3, spec 2.9): one latest-wins
        // active row per (record_key, kind). `suppress` drops the record from
        // reconcile clustering; `delete` does the same and stops the cell-data
        // read lane serving it (an active `protect` wins over a `delete`);
        // `protect` forces it master on the read path. Applied only when the
        // overlay table exists, so an empty table is a byte-exact no-op.
        Some(kind @ ("protect_record" | "suppress_record" | "delete_record")) => {
            create_ddl_table(session, "record_overlays")?;
            let record_key = field("record_key");
            let overlay_kind = match kind {
                "protect_record" => "protect",
                "delete_record" => "delete",
                _ => "suppress",
            };
            if !record_key.is_empty() {
                er_entities::record_overlay::delete::clear(
                    session.connection(),
                    record_key,
                    overlay_kind,
                )?;
                er_entities::record_overlay::create::set(
                    session.connection(),
                    record_key,
                    overlay_kind,
                    field("created_by"),
                    applied_at,
                    action_id,
                )?;
            }
        }
        Some("retract_record_overlay") => {
            create_ddl_table(session, "record_overlays")?;
            let record_key = field("record_key");
            let overlay_kind = field("kind"); // "protect" | "suppress" | "delete"
            if !record_key.is_empty() && matches!(overlay_kind, "protect" | "suppress" | "delete") {
                er_entities::record_overlay::update::retract(
                    session.connection(),
                    applied_at,
                    record_key,
                    overlay_kind,
                )?;
            }
        }
        // Verify a row or a cell (spec 2.9): one latest-wins active row per
        // (record_key, attribute), an absent attribute marking the whole row.
        // Verification is read-side metadata — reconcile never reads it.
        Some("verify_record") => {
            create_ddl_table(session, "record_verifications")?;
            let record_key = field("record_key");
            let attribute = action.get("attribute").and_then(serde_json::Value::as_str);
            if !record_key.is_empty() {
                er_entities::record_verification::delete::clear(
                    session.connection(),
                    record_key,
                    attribute,
                )?;
                er_entities::record_verification::create::set(
                    session.connection(),
                    record_key,
                    attribute,
                    field("created_by"),
                    applied_at,
                    action_id,
                )?;
            }
        }
        Some("unverify_record") => {
            create_ddl_table(session, "record_verifications")?;
            let record_key = field("record_key");
            let attribute = action.get("attribute").and_then(serde_json::Value::as_str);
            if !record_key.is_empty() {
                er_entities::record_verification::update::retract(
                    session.connection(),
                    applied_at,
                    record_key,
                    attribute,
                )?;
            }
        }
        _ => {}
    }
    Ok(labels)
}

/// Populate `review_queue` with the gray-band pairs — active `match_scores`
/// whose probability lands in `[review_low, auto_merge)` — as open `gray_band`
/// pair reviews (S4.5 / design §7.10). Idempotent via a MERGE on the pair +
/// reason: a re-run refreshes probability/waterfall + `last_seen_run_id` and
/// leaves `review_id`/`first_seen_run_id`/`status` intact. The review_id is a
/// deterministic key so the same pair keeps its review across runs.
///
/// NOTE: assertion-adjusted exclusion (pairs an `always`/`never` assertion
/// already decides) is a later refinement; the base path reviews every
/// gray-band pair.
///
/// # Errors
/// Propagates lake DDL / MERGE errors.
pub fn write_reviews(session: &Session, config: &Config, run_id: &str, run_at: &str) -> Result<()> {
    create_ddl_table(session, "review_queue")?;
    // The gray-band source folds into the statement's USING subquery, so the
    // whole upsert is one declared MERGE (no staging table).
    er_entities::review::update::upsert_gray_band(
        session.connection(),
        run_id,
        run_at,
        config.thresholds.review_low,
        config.thresholds.auto_merge,
    )?;
    Ok(())
}

/// Surface never-cut escalations (PR 1.3c) as open `never_unsatisfiable` pair
/// reviews — a `never` pair the fixpoint could not separate without cutting a
/// protected record. Idempotent via a MERGE on the pair + reason, like the
/// gray-band writer, so a re-run keeps the same `review_id`/`first_seen_run_id`
/// and only refreshes `last_seen_run_id`. Called only when a protect overlay is
/// active AND escalations exist, so the base path never touches `review_queue`
/// (the determinism contract holds). `escalations` carries canonicalized
/// (`rec_a_key < rec_b_key`) pairs, matching the review_queue pair invariant.
///
/// # Errors
/// Propagates lake DDL / MERGE errors.
fn write_never_unsatisfiable_reviews(
    session: &Session,
    run_id: &str,
    run_at: &str,
    escalations: &[(String, String, String)],
) -> Result<()> {
    if escalations.is_empty() {
        return Ok(());
    }
    create_ddl_table(session, "review_queue")?;
    // One declared MERGE per escalation (the set is small by construction: a
    // protected record inside an unsatisfiable never is a steward-path rarity).
    for (a, b, _assertion_id) in escalations {
        er_entities::review::update::upsert_never_unsatisfiable(
            session.connection(),
            a,
            b,
            run_id,
            run_at,
        )?;
    }
    Ok(())
}

/// The canonical (smaller, larger) ordering of a record pair.
fn canon(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

/// Load the active assertions from `lake.main.assertions` (empty if the table
/// isn't there yet — a lake whose steward drain hasn't run).
///
/// # Errors
/// Propagates a non-missing-table query error.
fn load_active_assertions(session: &Session) -> Result<Vec<Assertion>> {
    let rows = match er_entities::assertion::read::active_pairs_live(session.connection()) {
        Ok(rows) => rows,
        Err(e) => {
            if is_missing_table(&e.to_string(), "assertions") {
                return Ok(Vec::new());
            }
            return Err(e.into());
        }
    };
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let kind = match r.kind.as_str() {
                "always" => AssertionKind::Always,
                "never" => AssertionKind::Never,
                _ => return None,
            };
            let (a, b) = canon(&r.rec_a_key, &r.rec_b_key);
            Some(Assertion {
                assertion_id: r.id,
                rec_a_key: a,
                rec_b_key: b,
                kind,
                active: true,
            })
        })
        .collect())
}

/// Active suppressed `record_key`s from `lake.main.record_overlays` (empty if the
/// table isn't there yet — a lake whose steward drain hasn't created it). A
/// suppressed record is dropped from every reconcile clustering input.
///
/// # Errors
/// Propagates a non-missing-table query error.
fn load_suppressed_keys(session: &Session) -> Result<BTreeSet<String>> {
    load_overlay_keys(session, "suppress")
}

/// The active overlay record keys of one kind, via the declared live statement
/// (empty when the overlay table hasn't been created yet).
fn load_overlay_keys(session: &Session, kind: &str) -> Result<BTreeSet<String>> {
    match er_entities::record_overlay::read::active_keys_by_kind_live(session.connection(), kind) {
        Ok(rows) => Ok(rows.into_iter().map(|r| r.record_key).collect()),
        Err(e) => {
            if is_missing_table(&e.to_string(), "record_overlays") {
                Ok(BTreeSet::new())
            } else {
                Err(e.into())
            }
        }
    }
}

/// Active protected `record_key`s from `lake.main.record_overlays` (empty if the
/// table isn't there yet — the same missing-table tolerance as suppress). A
/// protected record is pinned master on the read path (PR 1.3b) AND is never-cut
/// by the reconcile never-cut fixpoint (PR 1.3c): no `never` rule may sever its
/// membership. Empty/absent overlay ⇒ reconcile is byte-identical to a run with
/// no protections (the determinism contract holds).
///
/// # Errors
/// Propagates a non-missing-table query error.
fn load_protected_keys(session: &Session) -> Result<BTreeSet<String>> {
    load_overlay_keys(session, "protect")
}

/// Active deleted `record_key`s from `lake.main.record_overlays` (empty if the
/// table isn't there yet — the same missing-table tolerance as suppress). A
/// deleted record is dropped from every reconcile clustering input, exactly
/// like a suppressed one — minus the protect interaction handled by the caller
/// (an active `protect` wins over a `delete`, spec 2.9's "a protected record
/// must survive it").
///
/// # Errors
/// Propagates a non-missing-table query error.
fn load_deleted_keys(session: &Session) -> Result<BTreeSet<String>> {
    load_overlay_keys(session, "delete")
}

/// The prefix on a synthetic assertion's id, so an escalation can say whether a
/// `never` came from a steward or from the tenant's own `constraints:` block.
/// Nothing persists these ids — `write_never_unsatisfiable_reviews` reads only
/// the pair — so the prefix exists purely to be legible in a message.
const CONSTRAINT_ASSERTION_PREFIX: &str = "constraint";

/// E3b: the config's `constraints:` block, enforced at the ENTITY level.
///
/// E3 compiles each constraint into a conjunct on every blocking rule, so a
/// violating pair is never generated as a candidate. That is the cheapest place
/// to enforce it and it is where "before similarity counts" is literally true —
/// but it does not survive transitive closure. On base_10, `crm:C001` and
/// `crm:C009` hold different emails so an `email` veto keeps that pair out of
/// scoring, while both are still compared to `webforms:W001`, whose placeholder
/// email normalizes to NULL and so trips no veto; connected components then puts
/// all three in one entity. The guarantee a tenant hears ("these two are never
/// the same entity") was only true of the pair, not of the partition.
///
/// This returns the violations as synthetic `never` assertions so the existing
/// [`never_cut_fixpoint`] separates them partition-level, with the escalation
/// behaviour it already has when every path runs through a protected record.
///
/// **The rule is not re-implemented — it is re-scoped.** The predicate used here
/// is the very string [`er_compile::constraint_conjuncts`] compiles into the
/// blocking rules, evaluated with `coalesce(…, false)` exactly as a WHERE clause
/// treats it. So the candidate-level rule and the entity-level rule cannot
/// disagree about what violates a constraint: there is one SQL expression and
/// two scopes for it — the pairs blocking generates, and the pairs that end up
/// co-clustered. Re-deriving the comparison in Rust would mean two
/// implementations of three-valued NULL logic, and the asymmetry bug this PR
/// also fixes is evidence of how that goes.
///
/// Scope. Only pairs inside a multi-record component are examined, which keeps
/// this bounded by cluster size rather than by the corpus: the fixpoint ignores
/// a `never` whose endpoints are not co-clustered anyway, so a corpus-wide
/// cartesian would compute the same answer and pay O(n²) for it.
///
/// Returns an empty vector when nothing is declared, so a config with no
/// `constraints:` block leaves reconcile byte-identical.
///
/// # Errors
/// Propagates the staging / scratch-read errors.
fn constraint_nevers(
    session: &Session,
    config: &Config,
    edges: &[PathEdge],
    nodes: &[String],
) -> Result<Vec<Assertion>> {
    if config.constraints.is_empty() {
        return Ok(Vec::new());
    }
    let conjuncts = er_compile::constraint_conjuncts(&config.constraints);
    if conjuncts.is_empty() {
        return Ok(Vec::new());
    }

    // What WOULD co-cluster, computed before never-cut removes anything — the
    // question is which pairs this run is about to put in one entity.
    let plain: Vec<(String, String)> = edges
        .iter()
        .map(|(a, b, _)| (a.clone(), b.clone()))
        .collect();
    let component = er_reconcile::cluster::label_propagate(nodes, &plain);
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for label in component.values() {
        *sizes.entry(label.as_str()).or_default() += 1;
    }
    let scope: Vec<(&String, &String)> = component
        .iter()
        .filter(|(_, label)| sizes.get(label.as_str()).copied().unwrap_or(0) > 1)
        .collect();
    if scope.is_empty() {
        return Ok(Vec::new());
    }

    let relation = if config.entity_type.is_person() {
        INT_STD_RECORDS
    } else {
        ACCT_INT_STD_RECORDS
    };
    // Re-runnable: a base pass followed by an incremental one is two reconciles
    // in one session, which is what `seed_lexicon` learned the hard way (E7).
    session.execute_batch("drop table if exists __constraint_scope")?;
    session.execute_batch(
        "create temp table __constraint_scope(record_key varchar, cluster_id varchar)",
    )?;
    // Inserted in batches rather than as one `VALUES (…), (…), …`. The literal
    // idiom `retire_other_models` uses is fine for a handful of models, but the
    // scope here is every record in a multi-record cluster — on a large corpus
    // that is millions of rows, and a single statement would be a SQL string
    // tens of megabytes wide.
    const SCOPE_BATCH: usize = 1_000;
    for chunk in scope.chunks(SCOPE_BATCH) {
        let rows: Vec<String> = chunk
            .iter()
            .map(|(key, label)| format!("('{}', '{}')", esc(key), esc(label)))
            .collect();
        session.execute_batch(&format!(
            "insert into __constraint_scope values {}",
            rows.join(", ")
        ))?;
    }

    // `not coalesce(<conjuncts>, false)` is the violation test, and the coalesce
    // is the whole of it: a conjunct that evaluates to NULL is not a pair that
    // is "maybe eligible", it is a pair blocking never emits. Mirroring that
    // exactly is what makes this agree with candidate generation.
    //
    // The join is driven from the SCOPE and not from the corpus on purpose: pair
    // up within a cluster first (an equality on cluster_id plus `>` for
    // canonical order, so each pair appears once), and only then look up the two
    // records' values. Starting from `{relation}` instead would ask the planner
    // to range-join the whole standardized corpus against itself and filter
    // afterwards.
    let eligible = conjuncts.join(" AND ");
    let found = session.query_scratch_strings(&format!(
        "select sl.record_key, sr.record_key \
         from __constraint_scope sl \
         join __constraint_scope sr \
           on sr.cluster_id = sl.cluster_id and sr.record_key > sl.record_key \
         join {relation} l on l.record_key = sl.record_key \
         join {relation} r on r.record_key = sr.record_key \
         where not coalesce({eligible}, false) \
         order by sl.record_key, sr.record_key"
    ))?;
    session.execute_batch("drop table __constraint_scope")?;

    Ok(found
        .into_iter()
        .filter_map(|row| {
            let (a, b) = (row.first()?.clone(), row.get(1)?.clone());
            let (a, b) = canon(&a, &b);
            Some(Assertion {
                assertion_id: format!("{CONSTRAINT_ASSERTION_PREFIX}:{a}|{b}"),
                rec_a_key: a,
                rec_b_key: b,
                kind: AssertionKind::Never,
                active: true,
            })
        })
        .collect())
}

/// Record, on each delivery's receipt, how its records landed against the
/// corpus: matched, gray-band, or genuinely new (E9b).
///
/// Derived from scores the run has ALREADY produced. An incremental pass has
/// just compared these very records against everything else, so screening is a
/// read over `match_scores` rather than a second scoring pass — the cheapest
/// possible place to answer it, and the only one where the answer is the same
/// verdict the run itself acted on.
///
/// Called after match and before reconcile, which is the first moment the
/// verdicts exist: the receipt is written during ingest, where they cannot.
///
/// Best-effort, deliberately. The delivery has landed and the corpus is
/// resolved; failing the run because a COUNT could not be written would
/// destroy work to report on it. A failure leaves the counts NULL, which the
/// schema defines as "not screened" rather than "nothing matched".
fn screen_deliveries(session: &Session, config: &Config, inputs: &PipelineInputs) {
    let (auto_merge, review_low) = (config.thresholds.auto_merge, config.thresholds.review_low);
    for (source, _) in inputs.deliveries {
        let counts = if config.entity_type.is_person() {
            er_entities::int_std_record::read::screening_counts(
                session.connection(),
                source,
                inputs.run_id,
                auto_merge,
                review_low,
            )
            .map(|rows| {
                rows.into_iter().next().map(|r| {
                    (
                        r.matched_count.unwrap_or(0),
                        r.review_count.unwrap_or(0),
                        r.unmatched_count.unwrap_or(0),
                    )
                })
            })
        } else {
            er_entities::acct_int_std_record::read::screening_counts(
                session.connection(),
                source,
                inputs.run_id,
                auto_merge,
                review_low,
            )
            .map(|rows| {
                rows.into_iter().next().map(|r| {
                    (
                        r.matched_count.unwrap_or(0),
                        r.review_count.unwrap_or(0),
                        r.unmatched_count.unwrap_or(0),
                    )
                })
            })
        };
        match counts {
            Ok(Some((matched, review, unmatched))) => {
                if let Err(e) = er_entities::ingest_batch::update::screening(
                    session.connection(),
                    matched,
                    review,
                    unmatched,
                    inputs.scored_at,
                    &format!("{}:{source}", inputs.run_id),
                ) {
                    eprintln!(
                        "run {}: screening {source} could not be recorded: {e}",
                        inputs.run_id
                    );
                } else {
                    eprintln!(
                        "run {}: {source} screened — {matched} matched, {review} to review, \
                         {unmatched} new",
                        inputs.run_id
                    );
                }
            }
            // No row means the delivery landed nothing this run (every record
            // unchanged, so none carries this batch id). Not screened, because
            // there was nothing to screen.
            Ok(None) => {}
            Err(e) => eprintln!("run {}: screening {source} failed: {e}", inputs.run_id),
        }
    }
}

/// Bring a lake's schema up to the compiled catalog, returning how many
/// statements were applied.
///
/// A CLI invocation is a lake job, and the design's rule is that every lake job
/// reconciles its lake first — but only the dispatcher did it. `er` drove a lake
/// through `create_ddl_table`, which is `CREATE TABLE IF NOT EXISTS`: it
/// creates a missing table and never touches an existing one. So a lake created
/// before a column was added never gained it, and the write that needed it
/// failed.
///
/// That is not hypothetical. E9b added `matched_count`, `review_count`,
/// `unmatched_count` and `screened_at` to `ingest_batches`; a lake older than
/// that produced
///
/// ```text
/// screening crm could not be recorded: Binder Error:
///   Referenced update column matched_count not found in table!
/// ```
///
/// on every ingest — and because the screening write is best-effort, the run
/// logged one line and reported success while recording nothing.
///
/// Additive changes apply in a transaction and are ledgered; a BREAKING
/// difference refuses and leaves the lake untouched, which is the same contract
/// the control plane holds itself to.
///
/// # Errors
/// A breaking difference, or a DDL/ledger failure.
pub fn reconcile_lake_schema(session: &Session) -> Result<usize> {
    let outcome = er_entity_diff::reconcile_lake(
        session.connection(),
        &er_entities::catalog::catalog(),
        "er-cli",
    )
    .map_err(|e| anyhow::anyhow!("lake schema: {e}"))?;
    Ok(outcome.applied.len())
}

/// S4.5 reconcile: cluster the active auto-merge pairs in `lake.main.match_scores`
/// into connected components, reconcile them against the prior
/// `lake.main.entity_membership` (INV-PERM), and write the resulting
/// membership / `entities` lifecycle / `entity_events` back to the lake.
///
/// NOTE: this is the pure-core path (label_propagate + reconcile_plan) wired to
/// the lake — correct for full-mode base resolution. The relational edge-cut
/// (`cut_edges`) still has no writer; tombstone attribution landed in D2 and is
/// the `departed` half below.
///
/// Two facts the pure plan cannot derive, because it sees only the old and new
/// partitions and "absent from the new partition" is equally true of a
/// tombstoned record and a suppressed one:
///
/// * a DEPARTURE — a record that left the corpus — which is filtered out of
///   `p_old` here (so the plan's orphan rule stops minting a fresh entity for
///   a deleted record) and announced as `member_removed` with
///   `cause: departed`;
/// * a RETIREMENT of an entity the membership prune emptied, which the plan
///   cannot see because the prune runs after it.
///
/// # Errors
/// Propagates lake DDL / query / write errors.
pub fn run_reconcile(
    session: &Session,
    config: &Config,
    run_id: &str,
    run_at: &str,
) -> Result<ReconcileReport> {
    let mut report = ReconcileReport::default();
    create_ddl_table(session, "entity_membership")?;
    create_ddl_table(session, "entities")?;
    create_ddl_table(session, "entity_events")?;

    let auto_merge = config.thresholds.auto_merge;
    let conn = session.connection();
    // Auto-merge edges carry their probability: never-cut severs the
    // lowest-probability edge on a path, so the weight is load-bearing.
    //
    // E5b-2c: when THIS run recorded a resolved ensemble, each member's edges
    // clear that member's own threshold. The run row is the source, not the
    // config, because a correction pass re-clusters scores a previous run
    // produced — reading today's config would apply a threshold that was never
    // applied to them. `None` takes the model-blind read, unchanged.
    let mut edges: Vec<PathEdge> = match run_member_thresholds(session, run_id)? {
        Some(members) => {
            // Narrow in SQL by the LOOSEST member's threshold — the smallest
            // cut the statement can make — then apply each member's own in
            // Rust, where the mapping from the run row lives. A row whose
            // identity the ensemble does not name contributes nothing, which
            // is `retire_other_models`' protection applied at read time.
            let min = members
                .iter()
                .map(|m| m.threshold)
                .fold(f64::INFINITY, f64::min);
            er_entities::match_score::read::auto_merge_edges_per_model(conn, min)?
                .into_iter()
                .filter(|r| {
                    members.iter().any(|m| {
                        m.model_version == r.model_version
                            && m.tf_snapshot_id == r.tf_snapshot_id
                            && r.match_probability >= m.threshold
                    })
                })
                .map(|r| (r.rec_a_key, r.rec_b_key, r.match_probability))
                .collect()
        }
        None => er_entities::match_score::read::auto_merge_edges_live(conn, auto_merge)?
            .into_iter()
            .map(|r| (r.rec_a_key, r.rec_b_key, r.match_probability))
            .collect(),
    };
    // The node universe is the person or Account standardized corpus, by
    // entity_type; everything else in reconcile (match_scores edges, assertions,
    // membership/entities/events) is shared + entity-agnostic.
    let nodes: Vec<String> = if config.entity_type.is_person() {
        er_entities::int_std_record::read::all_keys_live(conn)?
            .into_iter()
            .map(|r| r.record_key)
            .collect()
    } else {
        er_entities::acct_int_std_record::read::all_keys_live(conn)?
            .into_iter()
            .map(|r| r.record_key)
            .collect()
    };
    // The corpus, kept before suppression narrows `nodes` below. A SUPPRESSED
    // record is still in the corpus and must keep its identity; a TOMBSTONED one
    // is not, and must lose it. Telling those two apart is the whole of D2, and
    // it is only possible here — `reconcile_plan` sees the old and new
    // partitions, where "absent from the new partition" is equally true of both.
    let corpus: BTreeSet<String> = nodes.iter().cloned().collect();

    // S4.4 assertion adjustment (identical to er-match's proven in-memory path).
    // Empty when the lake has no assertions, so the base run is unchanged.
    let assertions = load_active_assertions(session)?;
    // Protected records (PR 1.3c steward overlay): never-cut may not sever a
    // protected record's membership, and (spec 2.9) an active protect wins over
    // a delete — a protected record is never deleted out from under its pin.
    // Empty/absent overlay ⇒ byte-identical to a run with no protections.
    // Loaded once here so the delete exclusion, the never-cut fixpoint and the
    // escalation surfacing below share the set.
    let protected = load_protected_keys(session)?;
    // Suppressed records (PR 1.3 steward overlay): drop them from EVERY
    // clustering input — nodes, match-score edges, and the pushed `always`
    // edges — because label_propagate rebuilds the node universe from the nodes
    // PLUS every edge endpoint, so a surviving edge would resurrect a suppressed
    // node. Suppress therefore wins over `always`. Empty/absent overlay ⇒ the
    // partition is byte-identical to a run with no suppressions.
    //
    // Deleted records (spec 2.9) narrow the corpus exactly like suppressed
    // ones, minus the records an active protect pins: those stay.
    let suppressed = load_suppressed_keys(session)?;
    let deleted = load_deleted_keys(session)?;
    let deletable: BTreeSet<String> = deleted
        .into_iter()
        .filter(|k| !protected.contains(k))
        .collect();
    let excluded: BTreeSet<String> = if deletable.is_empty() {
        suppressed.clone()
    } else {
        suppressed.union(&deletable).cloned().collect()
    };
    // A deleted record also leaves the CORPUS, unlike a suppressed one: no
    // singleton identity is minted for it, its prior membership falls into
    // `departed` (a `member_removed`/`cause: departed` event, the same ledger
    // line a source tombstone writes) and the membership prune below drops its
    // row. Suppress keeps a singleton identity; delete retires it.
    let corpus: BTreeSet<String> = if deletable.is_empty() {
        corpus
    } else {
        corpus.difference(&deletable).cloned().collect()
    };
    if !excluded.is_empty() {
        edges.retain(|(a, b, _)| !excluded.contains(a) && !excluded.contains(b));
    }
    let nodes: Vec<String> = if excluded.is_empty() {
        nodes
    } else {
        nodes
            .into_iter()
            .filter(|n| !excluded.contains(n))
            .collect()
    };
    for a in assertions
        .iter()
        .filter(|a| a.kind == AssertionKind::Always)
    {
        if excluded.contains(&a.rec_a_key) || excluded.contains(&a.rec_b_key) {
            continue; // suppress/delete wins over always
        }
        // `always`: a protected edge (prob 1.0 >= cut_protect) never-cut can't sever.
        edges.push((a.rec_a_key.clone(), a.rec_b_key.clone(), 1.0));
    }
    let mut nevers: Vec<Assertion> = assertions
        .iter()
        .filter(|a| a.kind == AssertionKind::Never)
        .cloned()
        .collect();
    // E3b: the tenant's own `constraints:` become `never`s too, so a veto holds
    // over the PARTITION and not just over the pair. Derived from the edge set as
    // it stands here — after suppression has removed records and after `always`
    // has added its edges — because the question is which pairs this run is
    // about to co-cluster. Empty unless `constraints:` is declared.
    let synthetic = constraint_nevers(session, config, &edges, &nodes)?;
    nevers.extend(synthetic.iter().cloned());
    // `never`: drop the direct edge (a bridge splits outright, no partition cut).
    let never_pairs: BTreeSet<(String, String)> = nevers
        .iter()
        .map(|a| (a.rec_a_key.clone(), a.rec_b_key.clone()))
        .collect();
    let before_never = edges.len();
    edges.retain(|(a, b, _)| !never_pairs.contains(&(a.clone(), b.clone())));
    report.links_cut = before_never - edges.len();
    // never-cut: sever the lowest-probability edge on any path still
    // co-clustering a never pair through OTHER records (S4.4.2). An edge
    // touching a protected record is off-limits; a never pair reachable only
    // through protected records escalates instead (surfaced below).
    if !nevers.is_empty() {
        let result = never_cut_fixpoint(
            &edges,
            &nevers,
            &nodes,
            config.clustering.cut_protect_probability,
            &protected,
            usize::try_from(config.clustering.max_iterations).unwrap_or(50),
        )
        .map_err(|e| anyhow::anyhow!("never-cut: {e:?}"))?;
        let cutset: BTreeSet<(String, String)> = result
            .cuts
            .iter()
            .map(|c| (c.rec_a_key.clone(), c.rec_b_key.clone()))
            .collect();
        let before_cut = edges.len();
        edges.retain(|(a, b, _)| !cutset.contains(&(a.clone(), b.clone())));
        report.links_cut += before_cut - edges.len();
        report.never_unsatisfiable = result.escalations.len();
        // Surface protect-induced contradictions: a never pair that could not be
        // separated without cutting a protected record is a `never_unsatisfiable`
        // review item (the designed reason code, already shown in the review UI).
        // Gated on a protect overlay existing so the review_queue — and the
        // determinism contract — is untouched on the base path. (High-confidence
        // escalations, possible pre-1.3c, stay silent until we rebaseline.)
        //
        // E3b widens the gate to a declared `constraints:` block, for the same
        // reason and with the same care: a constraint the fixpoint could not
        // satisfy is a question for a human, and the commonest way to produce one
        // is a steward `always` that contradicts the tenant's own veto — those
        // edges carry probability 1.0, so they are uncuttable and the pair
        // escalates rather than either rule silently winning. A config with
        // neither constraints nor protections still never touches `review_queue`.
        if (!protected.is_empty() || !synthetic.is_empty()) && !result.escalations.is_empty() {
            write_never_unsatisfiable_reviews(session, run_id, run_at, &result.escalations)?;
        }
    }
    let edges: Vec<(String, String)> = edges.into_iter().map(|(a, b, _)| (a, b)).collect();
    report.links = edges.len();

    // Prior active membership (empty on the first run), MINUS the records that
    // have left the corpus.
    //
    // The filter is load-bearing. `reconcile_plan`'s orphan rule gives every
    // prior record the clustering placed nowhere a brand-new singleton entity —
    // right for a suppressed record, which still exists and should keep an
    // identity, and wrong for a tombstoned one, which does not. Unfiltered, a
    // deleted record was minted a fresh entity with a `created` event, and the
    // membership prune below then emptied it: the lake ended up with an ACTIVE
    // entity holding zero members, announced to the world as created. Deletion
    // did not delete; it allocated.
    //
    // Departures are collected rather than merely dropped, because a record
    // leaving is a fact the ledger owes a subscriber — see the events appended
    // after the plan.
    let mut p_old: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut departed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in er_entities::entity_membership::read::all_pairs_live(conn)? {
        if corpus.contains(&r.record_key) {
            p_old.entry(r.entity_id).or_default().push(r.record_key);
        } else {
            departed.entry(r.entity_id).or_default().push(r.record_key);
        }
    }

    let labels = label_propagate(&nodes, &edges);
    let mut by_label: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (record_key, label) in &labels {
        by_label
            .entry(label.clone())
            .or_default()
            .push(record_key.clone());
    }
    let p_new: Vec<Vec<String>> = by_label.into_values().collect();
    report.records = p_new.iter().map(Vec::len).sum();
    report.entities = p_new.len();
    report.multi_record_entities = p_new.iter().filter(|members| members.len() > 1).count();

    // Continue the entity-id counter past every entity ever minted, so a new
    // phase's ids never collide with persisted ones.
    let minted: i64 = er_entities::resolved_entity::read::count_live(conn)?
        .first()
        .and_then(|r| r.n)
        .unwrap_or(0);
    // Entity ids are deterministic UUIDv7s: the run's logical clock + a mint
    // counter continuing past every entity ever minted — rerun-reproducible,
    // collision-free across runs (a later run mints under a later clock).
    let ids = DeterministicV7Factory::from_lake_timestamp(run_at, minted.max(0) as u64)
        .map_err(|e| anyhow::anyhow!("reconcile run_at: {e}"))?;
    let plan = reconcile_plan(&p_old, &p_new, &ids);

    if !plan.assignments.is_empty() {
        // Staged through an appender (#558), as #1409 did for events. This
        // used to be ONE `create … as select * from (values (…), (…), …)` with
        // a tuple per assigned record. At 1M records DuckDB parsed a
        // million-tuple literal and reconcile peaked at 8.3 GB RSS; at 10M the
        // pod was OOMKilled at 26Gi.
        session.execute_batch(
            "drop table if exists __mem_src; \
             create temp table __mem_src (source_system varchar, source_record_id varchar, \
             record_key varchar, entity_id varchar)",
        )?;
        {
            let mut appender =
                session
                    .connection()
                    .appender_to_catalog_and_db("__mem_src", "temp", "main")?;
            for a in &plan.assignments {
                let (sys, srid) = a
                    .record_key
                    .split_once(':')
                    .unwrap_or((a.record_key.as_str(), ""));
                appender.append_row(duckdb::params![sys, srid, a.record_key, a.entity_id])?;
            }
            appender.flush()?;
        }
        er_entities::entity_membership::update::upsert_from_src(
            session.connection(),
            run_at,
            run_id,
        )?;
        session.execute_batch("drop table __mem_src")?;
    }

    // Membership is upsert-only, so a record that has LEFT the corpus (a
    // tombstone, which standardize drops) keeps its row and still reads as a
    // member of an entity — deletion did not delete. Prune against the
    // standardized corpus rather than against the clustering node set, because
    // the node set also excludes suppressed records, and a suppressed record is
    // still in the corpus and must keep its membership.
    session.execute_batch("drop table if exists __membership_live")?;
    session.execute_batch(&format!(
        "create temp table __membership_live as select record_key from {}",
        if config.entity_type.is_person() {
            INT_STD_RECORDS
        } else {
            ACCT_INT_STD_RECORDS
        }
    ))?;
    if !deletable.is_empty() {
        // A steward-deleted record is still in int_std_records (the lake is
        // append-only), so without this its membership row survives the prune
        // and it reads as a member of an entity it no longer belongs to. Keys
        // cross through the same values-table + `esc` quoting as `__mem_src`.
        let rows: Vec<String> = deletable
            .iter()
            .map(|k| format!("('{}')", esc(k)))
            .collect();
        session.execute_batch(&format!(
            "delete from __membership_live where record_key in (select * from (values {}) as t(record_key))",
            rows.join(", ")
        ))?;
    }
    er_entities::entity_membership::delete::absent_from_corpus(session.connection())?;
    session.execute_batch("drop table __membership_live")?;

    if !plan.transitions.is_empty() {
        // Appender-staged for the same reason as __mem_src (#558): one
        // transition per entity, so a 10M corpus made a ~10M-tuple literal.
        session.execute_batch(
            "drop table if exists __ent_src; \
             create temp table __ent_src (entity_id varchar, status varchar, \
             merged_into varchar)",
        )?;
        {
            let mut appender =
                session
                    .connection()
                    .appender_to_catalog_and_db("__ent_src", "temp", "main")?;
            for t in &plan.transitions {
                appender.append_row(duckdb::params![t.entity_id, t.status, t.merged_into])?;
            }
            appender.flush()?;
        }
        er_entities::resolved_entity::update::upsert_from_src(
            session.connection(),
            run_at,
            run_id,
        )?;
        session.execute_batch("drop table __ent_src")?;
    }

    // The two things the pure plan could not derive, because both need the
    // corpus — recorded AFTER the plan's own transitions so a retirement wins
    // over an `active` the plan may have written for the same entity.
    //
    // 1. A DEPARTURE. `member_removed` with `cause: departed`, attributed to the
    //    entity the record was actually in. Before this the only cause that
    //    existed was `recluster`, so a deletion reached a subscriber claiming
    //    the model had changed its mind about where the record belonged.
    let mut events = plan.events;
    for (entity_id, keys) in &departed {
        let mut keys = keys.clone();
        // Sorted because `details_hash` digests these bytes and the digest is
        // part of the event ordering: an unsorted list would make the same
        // departure hash differently between reruns.
        keys.sort();
        events.push(PlannedEvent::new(
            entity_id,
            MEMBER_REMOVED,
            serde_json::json!({ "member_keys": keys, "cause": DEPARTED }),
        ));
    }

    // 2. A RETIREMENT. An entity exists because records resolved to it, so one
    //    with no members left is a tombstone the lifecycle never recorded. The
    //    plan retires an entity whose members all moved WITHIN the clustering;
    //    it cannot see one emptied by the prune, which is why this is read from
    //    the lake after that prune rather than planned before it.
    let orphaned: Vec<String> = er_entities::resolved_entity::read::orphaned_live(conn)?
        .into_iter()
        .map(|r| r.id)
        .collect();
    if !orphaned.is_empty() {
        for entity_id in &orphaned {
            // What it lost is what just left it. For the departure case that is
            // the tombstoned keys; where the plan moved them instead it already
            // said so, and an empty list here reads as "emptied by moves the
            // ledger already describes" rather than inventing a cause.
            let mut lost = departed.get(entity_id).cloned().unwrap_or_default();
            lost.sort();
            events.push(PlannedEvent::new(
                entity_id,
                RETIRED,
                serde_json::json!({ "member_keys": lost }),
            ));
        }
        let rows: Vec<String> = orphaned
            .iter()
            .map(|id| format!("('{}', '{RETIRED}', null)", esc(id)))
            .collect();
        session.execute_batch("drop table if exists __ent_src")?;
        session.execute_batch(&format!(
            "create temp table __ent_src as select * from (values {}) \
             as t(entity_id, status, merged_into)",
            rows.join(", ")
        ))?;
        er_entities::resolved_entity::update::upsert_from_src(
            session.connection(),
            run_at,
            run_id,
        )?;
        session.execute_batch("drop table __ent_src")?;
    }

    // One ordered write. The appended events are re-sorted into the S4.5.4 D1
    // order rather than left in a tail: `seq` is the ledger's reading order, and
    // a run whose departures all sat after its merges would describe the same
    // facts in an order no other run uses.
    sort_planned_events(&mut events);
    // Staged through the session's own catalog and written in ONE statement
    // (#1409): one INSERT per event was one DuckLake transaction per event —
    // parse, plan, commit, fsync — and at 260k records that was the whole of a
    // reconcile running past half an hour while match took seconds.
    session.execute_batch(
        "drop table if exists __event_src; \
         create temp table __event_src (id varchar, seq bigint, run_id varchar, \
         entity_id varchar, event_type varchar, details varchar, details_hash varchar)",
    )?;
    {
        let mut appender =
            session
                .connection()
                .appender_to_catalog_and_db("__event_src", "temp", "main")?;
        for (i, e) in events.iter().enumerate() {
            let details = serde_json::to_string(&e.details).unwrap_or_else(|_| "{}".to_string());
            // Content-derived and rerun-stable: the retired per-run counter
            // stream minted DUPLICATE event ids across runs (it restarted at 0).
            let event_id = er_ids::natural_id("entity_events", &[run_id, &i.to_string()]);
            appender.append_row(duckdb::params![
                event_id,
                i64::try_from(i).unwrap_or(i64::MAX),
                run_id,
                e.entity_id,
                e.event_type,
                details,
                e.details_hash,
            ])?;
        }
        appender.flush()?;
    }
    if !events.is_empty() {
        er_entities::entity_event::create::append_from_src(session.connection(), run_at)?;
    }
    session.execute_batch("drop table __event_src")?;
    Ok(report)
}

/// What one reconcile did, for the task ledger and the run page (#1526).
///
/// Counted where reconcile already holds the values, so describing a run costs
/// no extra read: the edge set it clustered, the links it removed to keep
/// `never` pairs apart, and the partition it produced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Links clustered: auto-merge pairs plus `always` assertions, after
    /// suppression and after every `never` cut.
    pub links: usize,
    /// Links removed so no `never` pair (a steward's or a declared constraint's)
    /// ends up in one entity: the direct pair edges plus the fixpoint's cuts.
    pub links_cut: usize,
    /// `never` pairs that could not be separated without cutting a protected
    /// record, each now a `never_unsatisfiable` review item.
    pub never_unsatisfiable: usize,
    /// Records placed in an entity this run.
    pub records: usize,
    /// Entities the records form.
    pub entities: usize,
    /// Of those, entities holding more than one record: the duplicates found.
    pub multi_record_entities: usize,
}

/// S4.6 golden: assemble `lake.main.golden_lineage` (who won each attribute +
/// the deciding rule) and `lake.main.golden_records` (the surviving values +
/// metadata) from the lake's int_std_records / entity_membership / entities, in
/// full-assembly mode. The generators are er-golden's; here they target lake
/// relations.
///
/// # Errors
/// Propagates the survivorship SQL / lake write errors.
pub fn run_golden(session: &Session, config: &Config, run_at: &str) -> Result<()> {
    if !config.entity_type.is_person() {
        return golden_task::run_account(session.connection(), config, run_at);
    }
    session.execute_batch(&format!("drop table if exists {GOLDEN_LINEAGE}"))?;
    let lineage_sql = er_golden::golden_lineage_sql(
        config,
        INT_STD_RECORDS,
        ENTITY_MEMBERSHIP,
        ENTITIES,
        run_at,
    )?;
    session.execute_batch(&format!("create table {GOLDEN_LINEAGE} as\n{lineage_sql}"))?;

    session.execute_batch(&format!("drop table if exists {GOLDEN_RECORDS}"))?;
    let records_sql = er_golden::golden_records_sql(
        config,
        GOLDEN_LINEAGE,
        INT_STD_RECORDS,
        ENTITY_MEMBERSHIP,
        ENTITIES,
        run_at,
    );
    session.execute_batch(&format!("create table {GOLDEN_RECORDS} as\n{records_sql}"))?;

    // Apply steward golden field overrides (mass-update) — but ONLY if any have
    // been staged. The table is created lazily by the first override action
    // (apply_staged_action), so an org that never used the feature has no
    // golden_overrides table, nothing runs, and golden_records is byte-identical
    // (the determinism contract holds — base fixtures are untouched).
    let overrides_present = session
        .lake_table_exists("golden_overrides")
        .unwrap_or(false);
    if overrides_present {
        // One declared UPDATE per overridable golden column (5 scalar + 6 address).
        use er_entities::golden_record::update as ov;
        let conn = session.connection();
        for apply in [
            ov::override_given_name,
            ov::override_family_name,
            ov::override_email,
            ov::override_phone_e164,
            ov::override_birth_date,
            ov::override_addr_number,
            ov::override_addr_street,
            ov::override_addr_unit,
            ov::override_addr_city,
            ov::override_addr_region,
            ov::override_addr_postal,
        ] {
            apply(conn, run_at)?;
        }
    }

    // The merge dialog's RECORD-keyed overrides (S2.8), applied AFTER the
    // entity-keyed pass so a dialog choice wins over a mass-update one. Each
    // UPDATE resolves the pinned record to its CURRENT entity through
    // entity_membership — which is the whole point: a review merge mints its
    // entity id at reconcile, after the override was staged, and this pass is
    // where the choice catches up with the entity the merge produced. Same
    // determinism argument: an empty/absent table matches zero rows.
    let record_overrides_present = session
        .lake_table_exists("golden_record_overrides")
        .unwrap_or(false);
    if record_overrides_present {
        use er_entities::golden_record::update as ov;
        let conn = session.connection();
        for apply in [
            ov::override_record_given_name,
            ov::override_record_family_name,
            ov::override_record_email,
            ov::override_record_phone_e164,
            ov::override_record_birth_date,
            ov::override_record_addr_number,
            ov::override_record_addr_street,
            ov::override_record_addr_unit,
            ov::override_record_addr_city,
            ov::override_record_addr_region,
            ov::override_record_addr_postal,
        ] {
            apply(conn, run_at)?;
        }
    }
    Ok(())
}

/// Whether a lake query error is "the table isn't there" (vs a real failure):
/// the DuckDB/DuckLake surface for a relation that the pipeline/drain hasn't
/// created yet. Lets readers treat an absent relation as empty.
fn is_missing_table(err: &str, relation: &str) -> bool {
    err.contains(&format!(
        "Catalog Error: Table with name {relation} does not exist"
    ))
}

/// The lake relations `doctor` inspects, by bare name, in pipeline order. The
/// DuckLake-resident outputs the Rust engine writes (the control-plane tables
/// live in Postgres, not here). Presence/row counts come from the Session's
/// catalog-introspection helpers; the names stay covered by the declared-names
/// gate.
const DOCTOR_RELATIONS: [&str; 12] = [
    "raw_records",
    "int_std_records",
    "match_scores",
    "entity_membership",
    "entities",
    "entity_events",
    "golden_records",
    "golden_lineage",
    "runs",
    "review_queue",
    "assertions",
    "ingest_batches",
];

/// The relations `doctor` probes for this entity type (#664). An account
/// tenant never writes the person standardized and golden relations; it writes
/// their `acct_` counterparts, so probing the person names reported three false
/// absences and `ok: false` on a healthy account lake. The entity-agnostic
/// relations are shared by both.
fn doctor_relations(entity_type: er_config::EntityType) -> [&'static str; 12] {
    DOCTOR_RELATIONS.map(|name| match (entity_type, name) {
        (er_config::EntityType::Account, "int_std_records") => "acct_int_std_records",
        (er_config::EntityType::Account, "golden_records") => "acct_golden_records",
        (er_config::EntityType::Account, "golden_lineage") => "acct_golden_lineage",
        _ => name,
    })
}

/// A read-only health report over the lake + config (`er doctor`): the config
/// fingerprint + versions, each lake relation's presence and row count, and the
/// latest run's status. `ok` is true once the core resolved relations
/// (`int_std_records`, `entity_membership`, `golden_records`, or their `acct_`
/// counterparts on an account config) are all present —
/// i.e. the pipeline has produced output — so a fresh, unpopulated lake reports
/// `ok: false` with every relation absent rather than erroring.
///
/// # Errors
/// Propagates a non-missing-table lake query error (a genuinely broken lake).
pub fn doctor(session: &Session, config: &Config) -> Result<serde_json::Value> {
    let probed = doctor_relations(config.entity_type);
    let mut relations = Vec::with_capacity(probed.len());
    let mut present: std::collections::BTreeMap<&str, bool> = std::collections::BTreeMap::new();
    for name in probed {
        let count = session.relation_row_count(name)?;
        present.insert(name, count.is_some());
        relations.push(serde_json::json!({
            "name": name,
            "present": count.is_some(),
            "rows": count.unwrap_or(0),
        }));
    }
    let [_, std_records, _, membership, _, _, golden, ..] = probed;
    let ok = [std_records, membership, golden]
        .iter()
        .all(|n| present.get(n).copied().unwrap_or(false));

    // The latest run (if the ledger exists): run_id + status + mode.
    let latest_run = match er_entities::run::read::latest_live(session.connection()) {
        Ok(rows) => rows
            .first()
            .map(|r| serde_json::json!({ "run_id": r.id, "status": r.status, "mode": r.mode })),
        Err(e) if is_missing_table(&e.to_string(), "runs") => None,
        Err(e) => return Err(e.into()),
    };

    Ok(serde_json::json!({
        "tenant": config.tenant,
        "config_hash": er_config::config_hash(config),
        "std_version": config.versions.std_version,
        "survivorship_version": config.versions.survivorship_version,
        "relations": relations,
        "latest_run": latest_run,
        "ok": ok,
    }))
}

/// Per-table `(file_count, delete_file_count)` as a JSON array.
fn stats_json(stats: &[(String, i64, i64)]) -> serde_json::Value {
    serde_json::Value::Array(
        stats
            .iter()
            .map(|(table, files, deletes)| {
                serde_json::json!({
                    "table": table,
                    "file_count": files,
                    "delete_file_count": deletes,
                })
            })
            .collect(),
    )
}

/// Lake maintenance (`er maintain`): flush inlined (catalog-resident) rows out to
/// Parquet, merge small adjacent data files, and expire snapshots older than
/// `expire_older_than` (a DuckDB interval string, e.g. `"7 days"` — keep it well
/// above the longest-running read). Returns the before/after per-table file
/// counts so an operator (or `GET /runs`) can see the compaction effect. This is
/// the data-plane op behind the `lake_maintain` schedulable job kind.
///
/// # Errors
/// Propagates the DuckLake maintenance call errors.
pub fn run_maintain(session: &Session, expire_older_than: &str) -> Result<serde_json::Value> {
    let before = session.lake_table_stats()?;
    session.flush_inlined_data()?;
    session.merge_adjacent_files(None, None)?;
    session.expire_snapshots(expire_older_than)?;
    let after = session.lake_table_stats()?;
    Ok(serde_json::json!({
        "expired_older_than": expire_older_than,
        "before": stats_json(&before),
        "after": stats_json(&after),
    }))
}

/// Everything a full-mode `run-all` needs beyond the config + lake session: the
/// lexicon seed, the per-source deliveries, the committed model, and the run's
/// id + volatile stamps.
pub struct PipelineInputs<'a> {
    pub lexicon: &'a [(String, String)],
    /// `(word, dictionary)` rows — the ignore-words dictionary, seeded per run
    /// and fingerprinted into the run ledger exactly like the lexicon.
    pub ignore_words: &'a [(String, String)],
    pub deliveries: &'a [(String, String)],
    pub model: &'a MatchModel<'a>,
    pub run_id: &'a str,
    pub ingested_at: &'a str,
    pub scored_at: &'a str,
    pub run_at: &'a str,
    /// The mode this run is actually executing (`full` / `incremental`), written
    /// to the ledger. Defaults to `full` via [`PipelineInputs::full`].
    pub mode: &'a str,
    /// Why this run is rebuilding, when it is not the ordinary case: an
    /// incremental run promoted by the drift guard records the drift here.
    pub rebuild_reason: Option<&'a str>,
    /// A `config.segments` name to restrict the match pass to (#54). The caller
    /// resolves the name against the published config and passes the predicate,
    /// so no SQL arrives from a request. Implies an incremental-shaped pass:
    /// restricting a FULL pass to a slice would be the destructive reading of
    /// scoping (see [`run_match_segment`]).
    pub segment: Option<(&'a str, &'a str)>,
}

impl<'a> PipelineInputs<'a> {
    /// The ordinary full-mode inputs: mode `full`, no rebuild reason.
    #[must_use]
    pub fn full(
        lexicon: &'a [(String, String)],
        ignore_words: &'a [(String, String)],
        deliveries: &'a [(String, String)],
        model: &'a MatchModel<'a>,
        run_id: &'a str,
        stamp: &'a str,
    ) -> Self {
        PipelineInputs {
            lexicon,
            ignore_words,
            deliveries,
            model,
            run_id,
            ingested_at: stamp,
            scored_at: stamp,
            run_at: stamp,
            mode: er_versions::MODE_FULL,
            rebuild_reason: None,
            segment: None,
        }
    }
}

/// The S4.0 run chain over the lake: seed lexicon -> ingest every delivery ->
/// standardize -> match -> reconcile -> golden, under one run id. The single
/// entry point the `er run-all` binary and the control-plane dispatcher share.
///
/// `inputs.mode` now decides which match pass runs, where before it only
/// labelled the ledger row: `incremental` scores the pairs touching new, changed
/// and departed records (S4.3.4) instead of re-scoring the corpus. Everything
/// downstream of match is unchanged and deliberately so — see
/// [`run_match_incremental`] for why that is equal to a full pass rather than
/// cheaper-but-approximate, and the note below for why reconcile stays whole.
///
/// # Errors
/// Propagates any stage error.
pub fn run_all(session: &Session, config: &Config, inputs: &PipelineInputs) -> Result<()> {
    run_all_ensemble(
        session,
        config,
        inputs,
        &[EnsembleMember {
            model: MatchModel { ..*inputs.model },
            name: SOLE_MEMBER_NAME,
        }],
    )
}

/// [`run_all`] with a [`StageObserver`]: the one-member wrapper over
/// [`run_all_ensemble_observed`], the way [`run_all`] wraps
/// [`run_all_ensemble`].
///
/// # Errors
/// As [`run_all`].
pub fn run_all_observed(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs,
    observer: &dyn StageObserver,
) -> Result<()> {
    run_all_ensemble_observed(
        session,
        config,
        inputs,
        &[EnsembleMember {
            model: MatchModel { ..*inputs.model },
            name: SOLE_MEMBER_NAME,
        }],
        observer,
    )
}

/// A per-stage progress seam for the composed pipeline entries ([`run_all`],
/// [`run_all_ensemble`], [`run_correct`]): the caller observes stage
/// boundaries without the engine knowing who listens. Stage names are the
/// task vocabulary of `er_schema::model::RUN_STAGES` (batch-orchestration-
/// design §3.1); the dispatcher's attempt reporter is the consumer, and
/// [`NoopObserver`] is everyone else. Observation must never change a run:
/// implementations do their own error handling and return nothing.
/// The run that buffered executions are attributed to, for the length of one
/// run.
///
/// A run-scoped static rather than a parameter on `observed()`, which has 13
/// call sites across several entry points — most of which have no run id to
/// hand. A run that never sets this simply records nothing, which is the right
/// behaviour for a path with nothing to attribute executions to.
static EXECUTION_RUN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Buffers executions for the length of a run and stops on drop.
///
/// RAII because the alternative is an early `?` leaving the recorder enabled
/// with no one draining it — which `er_obs::executions::disable` exists to make
/// harmless, but only if it is actually called.
struct ExecutionScope;

impl ExecutionScope {
    fn new(run_id: &str) -> Self {
        *EXECUTION_RUN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(run_id.to_string());
        er_obs::executions::enable();
        Self
    }
}

impl Drop for ExecutionScope {
    fn drop(&mut self) {
        er_obs::executions::disable();
        *EXECUTION_RUN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// Record one DAG pod task's statement executions under `stage` (#1330).
///
/// The composed pipeline records through `observed()`; a DAG pod runs ONE stage
/// function directly and never passed through it, so the per-attempt cost the
/// roll-up bills (`run_costs`) had no statements to share across. Same recorder,
/// same best-effort contract: a recording failure is logged, never the task's.
/// Only for a task that already writes the lake, because the drain is a lake write.
pub fn with_recorded_executions<T>(
    session: &Session,
    run_id: &str,
    stage: &str,
    f: impl FnOnce() -> T,
) -> T {
    let _scope = ExecutionScope::new(run_id);
    let out = f();
    drain_executions(session, stage);
    out
}

/// Write one stage's buffered executions to the lake.
///
/// Best effort throughout, per `reporter.rs`'s contract that observation must
/// never change a run: every failure is logged and swallowed. A run must not
/// fail because its own telemetry could not be written.
fn drain_executions(session: &Session, stage: &str) {
    let Some(run_id) = EXECUTION_RUN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    else {
        return;
    };
    let (rows, dropped) = er_obs::executions::take();
    if rows.is_empty() && dropped == 0 {
        return;
    }
    if dropped > 0 {
        // Never silent. A dropped row the table does not mention reads as
        // "we captured everything".
        tracing::warn!(
            er.stage = %stage,
            dropped,
            "statement executions exceeded the buffer cap; rows were dropped"
        );
    }

    // Held across the write: `append_rows` opens a `db.query` span of its own,
    // and recording it would make the table grow by describing its own writes.
    let _guard = er_obs::executions::guard();

    // One timestamp for the whole batch: they were written together, and a
    // per-row clock read would imply a precision the rows do not have.
    let recorded_at = chrono::Utc::now()
        .format("%Y-%m-%d %H:%M:%S%.6f")
        .to_string();
    let appended: Vec<er_entities::statement_execution::AppendRow> = rows
        .into_iter()
        .enumerate()
        .map(|(index, execution)| {
            let seq = i64::try_from(index).unwrap_or(i64::MAX);
            er_entities::statement_execution::AppendRow {
                id: execution_id(&run_id, stage, seq),
                run_id: run_id.clone(),
                stage: stage.to_string(),
                seq,
                statement: execution.statement,
                kind: execution.kind.to_string(),
                store: execution.store,
                relation: execution.relation,
                duration_ms: execution.duration_ms,
                row_count: execution.row_count,
                outcome: execution.outcome,
                // Wall time, and the column says so. See the entity: the
                // recorder has only a monotonic instant and the system clock,
                // so a run-logical stamp would be fabricated.
                created_at: recorded_at.clone(),
                updated_at: recorded_at.clone(),
            }
        })
        .collect();

    let count = appended.len();
    match er_entities::statement_execution::append_rows(session.connection(), &appended) {
        Ok(_) => tracing::debug!(er.stage = %stage, count, "statement executions recorded"),
        Err(e) => tracing::warn!(
            er.stage = %stage,
            count,
            error = %e,
            "recording statement executions failed; the run is unaffected"
        ),
    }
}

/// `sha256('statement_executions:' || run_id || ':' || stage || ':' || seq)`,
/// matching the id the entity documents — deterministic, so a replayed fixture
/// produces the same rows and a re-run overwrites rather than double-counting.
fn execution_id(run_id: &str, stage: &str, seq: i64) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(format!("statement_executions:{run_id}:{stage}:{seq}"));
    hex::encode(hasher.finalize())
}

pub trait StageObserver {
    fn stage_started(&self, stage: &str);
    /// `snapshot_end` is the lake head after the stage's last commit; `None`
    /// when it could not be read (never fails the stage).
    fn stage_succeeded(&self, stage: &str, snapshot_end: Option<i64>);
    fn stage_failed(&self, stage: &str, detail: &str);
}

/// The observer every caller without a ledger uses: the CLI, the tests, and
/// every pre-reporter call site.
pub struct NoopObserver;
impl StageObserver for NoopObserver {
    fn stage_started(&self, _stage: &str) {}
    fn stage_succeeded(&self, _stage: &str, _snapshot_end: Option<i64>) {}
    fn stage_failed(&self, _stage: &str, _detail: &str) {}
}

/// Bracket one stage group for the observer: started before, succeeded with
/// the lake head after, failed with the chain-flattened text on error. The
/// snapshot read is catalog introspection (one `ducklake_snapshots` probe),
/// never a relation read.
fn observed<T>(
    session: &Session,
    observer: &dyn StageObserver,
    stage: &str,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    // The stage span. Every span the stage creates beneath it — and after the
    // emitters land, that is one per SQL statement — hangs off this one, which
    // is how a statement is attributed to its stage and, through the `run`
    // span above, to its org, dataset and run without any of them being passed
    // as an argument.
    //
    // `tracing` span names must be literals, so the per-stage name rides
    // `otel.name`. `er.stage` stays bounded: RUN_STAGES has eleven members.
    let span = tracing::info_span!(
        "stage",
        otel.name = %stage,
        er.stage = %stage,
        er.duration_ms = tracing::field::Empty,
        er.outcome = tracing::field::Empty,
        er.snapshot_end = tracing::field::Empty,
    );
    let _entered = span.enter();

    // The stage's own wall clock. `StageObserver` has never carried one, even
    // though `duration_ms` is one of the eleven promoted counters — the ledger
    // has been taking its timing from SQL `now()` at each boundary instead.
    // Measuring it here means the span and the ledger agree.
    let started = std::time::Instant::now();
    observer.stage_started(stage);
    match f() {
        Ok(v) => {
            let elapsed = started.elapsed();
            let snapshot_end = session.latest_snapshot_version().ok();
            span.record("er.duration_ms", elapsed.as_millis());
            span.record("er.outcome", "ok");
            if let Some(end) = snapshot_end {
                span.record("er.snapshot_end", end);
            }
            tracing::info!(
                er.stage = %stage,
                duration_ms = elapsed.as_millis(),
                snapshot_end,
                "stage succeeded"
            );
            observer.stage_succeeded(stage, snapshot_end);
            // After the observer, so a failure to record cannot delay the
            // ledger, and inside the stage span so the drain's own append is
            // attributed to this stage rather than leaking into the next.
            drain_executions(session, stage);
            Ok(v)
        }
        Err(e) => {
            let elapsed = started.elapsed();
            // Flattened with the alternate formatter, which walks the source
            // chain — `to_string` alone yields only the outermost message, and
            // an error's Display must never interpolate its own source.
            let detail = format!("{e:#}");
            span.record("er.duration_ms", elapsed.as_millis());
            span.record("er.outcome", "error");
            tracing::error!(
                er.stage = %stage,
                duration_ms = elapsed.as_millis(),
                error = %detail,
                "stage failed"
            );
            observer.stage_failed(stage, &detail);
            // A failed stage's executions are the ones worth having: they say
            // which statement was running when it died.
            drain_executions(session, stage);
            Err(e)
        }
    }
}

/// [`run_all`] for an ENSEMBLE: `members` is the published config's `models:`
/// list resolved against the registry, in config order. A one-member slice is
/// exactly [`run_all`], which is how the single-model path keeps its behaviour
/// without a second code path to keep in step.
///
/// # Errors
/// Propagates every stage's error, as [`run_all`] does.
pub fn run_all_ensemble(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs,
    members: &[EnsembleMember],
) -> Result<()> {
    run_all_ensemble_observed(session, config, inputs, members, &NoopObserver)
}

/// [`run_all_ensemble`] with a [`StageObserver`]: the stage groups below are
/// the task vocabulary the dispatcher's attempt ledger records (batch-
/// orchestration-design §3.1), bracketed so the observer sees every boundary
/// without the stages knowing it exists.
///
/// # Errors
/// Propagates every stage's error, as [`run_all`] does.
pub fn run_all_ensemble_observed(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs,
    members: &[EnsembleMember],
    observer: &dyn StageObserver,
) -> Result<()> {
    assert!(
        !members.is_empty(),
        "a run always scores with at least one member"
    );

    // The run span, parent of all eleven stage spans and therefore of every
    // statement span beneath them.
    //
    // It carries only what a run knows about ITSELF. Org and dataset are
    // deliberately absent: the dispatcher already enters a `job` span that
    // carries them, this span is created inside it, and `tracing` context is
    // ambient — so they are inherited rather than passed. That is what keeps
    // `PipelineInputs` (21 struct-literal construction sites) from needing a
    // new field, and what will keep the 218 generated query functions from
    // needing one either.
    let (model_version, tf_snapshot_id) = ensemble_identity(members);
    let run = tracing::info_span!(
        "run",
        er.run_id = %inputs.run_id,
        er.mode = %inputs.mode,
        er.model_version = %model_version,
        er.tf_snapshot_id = %tf_snapshot_id,
        er.members = members.len(),
        er.rebuild_reason = inputs.rebuild_reason.unwrap_or(""),
        er.segment = inputs.segment.map_or("", |(name, _)| name),
    );
    let _entered = run.enter();
    // Buffer executions for the length of this run; `observed()` drains once
    // per stage. Dropped on every exit path, including an early `?`.
    let _executions = ExecutionScope::new(inputs.run_id);
    tracing::info!(
        er.run_id = %inputs.run_id,
        er.mode = %inputs.mode,
        "run starting"
    );

    observed(session, observer, "init", || {
        stage_init(session, config, inputs, members)
    })?;
    observed(session, observer, "ingest", || {
        stage_ingest(session, config, inputs)
    })?;
    observed(session, observer, "standardize", || {
        stage_standardize(session, config, inputs)
    })?;
    observed(session, observer, "match", || {
        stage_match(session, config, inputs, members)
    })?;
    observed(session, observer, "reconcile", || {
        stage_reconcile(session, config, inputs)
    })?;
    observed(session, observer, "assemble", || {
        stage_assemble(session, config, inputs)
    })?;
    observed(session, observer, "finish", || {
        stage_finish(session, inputs).map(|_| ())
    })?;
    Ok(())
}

// --- the stages, one public function each -----------------------------------
//
// Why these are functions rather than closures inside the composed entry: the
// Kubernetes executor runs each stage in its OWN pod (one task per stage,
// batch-orchestration-design §3.1), so both orchestrators — this file's
// `run_all_ensemble_observed` and er-server's compiled DAG — must drive the
// same code. A stage reimplemented on the DAG side would be the class of bug
// where a run behaves differently depending on which executor claimed it,
// invisible until the two disagree in production. One implementation per
// stage, two orchestrators.

/// The `init` stage: the run ledger row and the lexicon seed.
///
/// The ledger records the ENSEMBLE's identity, not one member's, because that
/// string is what the drift guard compares across runs — see
/// [`ensemble_identity`].
///
/// # Errors
/// Propagates the `runs` write and the lexicon seed.
pub fn stage_init(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
    members: &[EnsembleMember<'_>],
) -> Result<()> {
    // The run ledger records the ENSEMBLE's identity, not one member's,
    // because that string is what the drift guard compares across runs —
    // see `ensemble_identity`.
    let (model_version, tf_snapshot_id) = ensemble_identity(members);
    let resolved = resolve_ensemble(config, members);
    let resolved_json = resolved.map(|r| serde_json::to_string(&r).unwrap_or_default());
    write_run_row(
        session,
        config,
        inputs.run_id,
        inputs.run_at,
        inputs.mode,
        &model_version,
        &tf_snapshot_id,
        Some(&lexicon_fingerprint(inputs.lexicon)),
        Some(&ignore_words_fingerprint(inputs.ignore_words)),
        inputs.rebuild_reason,
        resolved_json.as_deref(),
    )?;
    seed_lexicon(session, inputs.lexicon)?;
    seed_ignore_words(session, inputs.ignore_words)?;
    Ok(())
}

/// The `ingest` stage: land every delivery, record its batch, and profile it.
///
/// Fan-out over N deliveries is this loop, not N tasks (§3.1): a delivery is
/// not independently retryable — the whole stage is pre-imaged and re-run.
///
/// # Errors
/// Propagates the first delivery's ingest or batch write. NOT the profile —
/// see below.
pub fn stage_ingest(session: &Session, config: &Config, inputs: &PipelineInputs<'_>) -> Result<()> {
    if !inputs.deliveries.is_empty() {
        // §9.1: retry the whole run's delivery set from its pre-image. The
        // immutable job inputs make this replay reproducible; blindly appending
        // them again would duplicate rows after a lost completion report.
        create_ddl_table(session, "raw_records")?;
        create_ddl_table(session, "ingest_batches")?;
        let tx = session.connection().unchecked_transaction()?;
        er_entities::raw_record::delete::by_batch(&tx, inputs.run_id)?;
        er_entities::ingest_batch::delete::by_run(&tx, inputs.run_id)?;
        tx.commit()?;
    }
    for (source, csv) in inputs.deliveries {
        run_ingest(
            session,
            config,
            source,
            csv,
            inputs.run_id,
            inputs.ingested_at,
            false,
        )?;
        write_ingest_batch(
            session,
            inputs.run_id,
            source,
            source,
            false,
            inputs.ingested_at,
        )?;
        auto_profile_delivery(session, config, inputs.run_id, source, inputs.ingested_at);
    }
    Ok(())
}

/// Profile what a delivery just landed, at the cheap tier, best-effort.
///
/// **Why automatic.** A profile's value is comparative: one describes a corpus,
/// a series shows it drifting. Nothing else in the product notices that a
/// delivery arrived 40% emptier than the last one.
///
/// To be exact about what exists: there is **no drift rule yet**. P001–P010
/// each judge a single profile in isolation, and a rule that compares two needs
/// a previous profile of the same subject to compare against — which, with
/// profiling triggered only by hand, there usually was not. This is what builds
/// the series; the rules that read it are a separate change. The ordering is
/// deliberate rather than incidental, because a drift rule shipped first would
/// have been correct code that almost never fired.
///
/// **Why tier 1 only.** Tier 2 measures blocking cost with a `GROUP BY` per
/// candidate column; that belongs behind an explicit request, not on the path
/// of every import. Tier 1 is one aggregate pass.
///
/// **Why best-effort.** Exactly `write_metric_snapshot`'s reasoning, and the
/// delivery is in an even stronger position: the rows are already landed and
/// the receipt is already written, so failing to DESCRIBE them must not fail
/// the run that landed them. A tenant whose import succeeds and whose profile
/// fails has their data; the reverse would be a regression caused entirely by
/// an observability feature.
fn auto_profile_delivery(
    session: &Session,
    config: &Config,
    run_id: &str,
    source: &str,
    ingested_at: &str,
) {
    // The id `write_ingest_batch` just MERGEd, so the profile and the receipt
    // name the same delivery.
    let batch_id = format!("{run_id}:{source}");
    let options = dedupe_core::profile::ProfileOptions {
        // Exact distinct counts on every import: this is one aggregate pass
        // over a single delivery, and the uniqueness verdict is the whole
        // point of profiling a freshly landed file — `is_unique` declines to
        // answer at all without them, so the approximate run would silence
        // the "your record id repeats" finding rather than weaken it.
        exact_distinct: true,
        sample: None,
    };
    let inputs = crate::profile::ProfileInputs {
        subject: crate::profile::Subject::Raw,
        source: Some(source),
        tier: 1,
        options: &options,
        account: !config.entity_type.is_person(),
        captured_at: ingested_at,
        ingest_batch_id: Some(&batch_id),
        // The delivery just landed under this config, so its key and mapping
        // are the ones to check it against (#1612).
        grain: config
            .sources
            .get(source)
            .map(|spec| crate::profile::SourceGrain {
                entity_type: config.entity_type,
                spec,
            }),
    };
    if let Err(e) = crate::profile::run_profile(session, &inputs) {
        eprintln!("run {run_id}: profiling the {source} delivery failed: {e:#}");
    }
}

/// The `standardize` stage: drop-and-rebuild of `int_std_records`.
///
/// # Errors
/// Propagates the rebuild.
pub fn stage_standardize(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
) -> Result<()> {
    run_standardize(session, config, inputs.run_at)?;
    auto_profile_standardized(session, config, inputs.run_id, inputs.run_at);
    Ok(())
}

/// Profile the standardized corpus the rebuild just produced, best-effort.
///
/// **Why this corpus and not only the deliveries.** Blocking and comparison
/// both operate on standardized columns, so this is the profile that can say
/// anything about the config a tenant is about to publish — a delivery's
/// profile describes a source's raw columns, which are one mapping away from
/// what the matcher reads. It is also the only subject where a column can
/// genuinely appear or disappear: the standardized column set comes from the
/// config's attribute mapping, so P012 has a real trigger here and none on the
/// raw subject.
///
/// **Approximate distinct counts, unlike the delivery profile.** That one turns
/// exact counts on because the uniqueness verdict is the whole point of looking
/// at a freshly landed file. Nothing here needs it: the advisories read fill
/// rates and value shares, and an exact `count(distinct)` is a per-column sort
/// over the whole corpus on every single run. The cheap tier has to stay cheap
/// at corpus scale or it stops running.
///
/// Best-effort for the same reason as everything else that describes a run's
/// output: the standardized table is already rebuilt and committed, so failing
/// to describe it must not fail the run that produced it.
fn auto_profile_standardized(session: &Session, config: &Config, run_id: &str, run_at: &str) {
    let options = dedupe_core::profile::ProfileOptions {
        exact_distinct: false,
        sample: None,
    };
    let inputs = crate::profile::ProfileInputs {
        subject: crate::profile::Subject::Standardized,
        source: None,
        tier: 1,
        options: &options,
        account: !config.entity_type.is_person(),
        captured_at: run_at,
        // Not a delivery: this describes the whole standardized corpus, which
        // every source contributed to.
        ingest_batch_id: None,
        grain: None,
    };
    if let Err(e) = crate::profile::run_profile(session, &inputs) {
        eprintln!("run {run_id}: profiling the standardized corpus failed: {e:#}");
    }
}

/// The `match` stage: score the corpus (full, incremental or segment), then
/// screen the deliveries.
///
/// Screening sits between match and reconcile: the first moment the verdicts
/// exist (the receipt is written during ingest, where they cannot) and before
/// reconcile changes the entity shape they describe.
///
/// # Errors
/// Propagates the scoring pass; screening is best-effort and cannot fail it.
pub fn stage_match(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
    members: &[EnsembleMember<'_>],
) -> Result<()> {
    // Incremental now covers ensembles too (E5b-2b); see
    // `run_match_ensemble_incremental` for what had to change.
    if inputs.mode == er_versions::MODE_INCREMENTAL || inputs.segment.is_some() {
        let deltas = run_match_ensemble_incremental(
            session,
            config,
            members,
            config.thresholds.review_low,
            inputs.run_id,
            inputs.scored_at,
            inputs.segment.map(|(_, predicate)| predicate),
        )?;
        for (member, delta) in members.iter().zip(&deltas) {
            eprintln!(
                "run {}: {} match for member '{}' over {}/{} records, {} scores invalidated{}{}",
                inputs.run_id,
                delta.mode,
                member.name,
                delta.delta_records,
                delta.corpus_records,
                delta.invalidated_scores,
                inputs
                    .segment
                    .map(|(name, _)| format!(", segment {name}"))
                    .unwrap_or_default(),
                delta
                    .full_reason
                    .as_ref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default(),
            );
        }
    } else {
        run_match_ensemble(
            session,
            config,
            members,
            config.thresholds.review_low,
            inputs.run_id,
            inputs.scored_at,
        )?;
    }
    // Screening, between match and reconcile: the first moment the verdicts
    // exist (the receipt is written during ingest, where they cannot) and
    // before reconcile changes the entity shape they describe.
    if !inputs.deliveries.is_empty() {
        screen_deliveries(session, config, inputs);
    }
    Ok(())
}

/// The `reconcile` stage: cluster the above-threshold graph into entities.
///
/// Whole-corpus in BOTH modes, deliberately: clustering is a function of the
/// edge set, connected components over the whole (small) above-threshold graph
/// is linear in edges and exactly reproducible, and the cost incremental mode
/// exists to avoid is the QUADRATIC pair generation in match. Re-clustering
/// from the full edge set also means the partition cannot drift from what a
/// full run would produce, which is the property the equivalence gate asserts.
///
/// # Errors
/// Propagates the clustering pass.
pub fn stage_reconcile(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
) -> Result<ReconcileReport> {
    run_reconcile(session, config, inputs.run_id, inputs.run_at)
}

/// The `assemble` stage: golden records, the review queue, then metrics and
/// quality.
///
/// The last two are best-effort: the run's results are already written, so
/// failing to DESCRIBE them must not fail the run that produced them.
///
/// # Errors
/// Propagates golden or the review queue.
pub fn stage_assemble(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
) -> Result<()> {
    run_golden(session, config, inputs.run_at)?;
    stage_assemble_after_golden(session, config, inputs)
}

/// Complete reviews, metrics and quality after the golden task has committed.
///
/// # Errors
/// Propagates review queue failures, as `stage_assemble` does.
pub fn stage_assemble_after_golden(
    session: &Session,
    config: &Config,
    inputs: &PipelineInputs<'_>,
) -> Result<()> {
    write_reviews(session, config, inputs.run_id, inputs.run_at)?;
    // Metrics last, and best-effort: the run's results are already written,
    // so a failure to describe them must not fail the run that produced
    // them.
    if let Err(e) = write_metric_snapshot(session, config, inputs.run_id, inputs.run_at) {
        eprintln!("run {}: metric snapshot failed: {e:#}", inputs.run_id);
    }
    // Quality scoring, when configured. Best-effort: the run's results are
    // already in the lake, so failing to DESCRIBE them must not fail the
    // run that produced them.
    if let Err(e) = write_record_quality(session, config, inputs.run_id, inputs.run_at) {
        eprintln!("run {}: quality scoring failed: {e:#}", inputs.run_id);
    }
    Ok(())
}

/// The `finish` stage: close the run's ledger row.
///
/// Returns the snapshot holding the run's results.
///
/// # Errors
/// Propagates the `runs` update.
pub fn stage_finish(session: &Session, inputs: &PipelineInputs<'_>) -> Result<i64> {
    write_run_end(session, inputs.run_id, inputs.run_at)
}

/// `correct`'s `init` stage: pin the PRIOR run's model identity and open a
/// `correct`-mode run row. Returns that identity, so a caller composing the
/// pass as a DAG can publish it in the run plan.
///
/// A correction pass has only the lake in scope — no registry — which is why
/// the resolved ensemble travels on the run row rather than being looked up:
/// re-reading today's config would re-cluster yesterday's scores under a
/// threshold that was never applied to them (E5b-2c).
///
/// # Errors
/// There is no prior run to correct, or the `runs` write failed.
pub fn stage_correct_init(
    session: &Session,
    config: &Config,
    run_id: &str,
    run_at: &str,
) -> Result<(String, String)> {
    let latest = er_entities::run::read::latest_live(session.connection()).map_err(|e| {
        if is_missing_table(&e.to_string(), "runs") {
            anyhow::anyhow!("no prior run to correct; run a full run first")
        } else {
            e.into()
        }
    })?;
    // A trained run always stamps both; an untrained prior run corrects with
    // empty identity rather than the old stringified-NULL literal.
    let (model_version, tf_snapshot_id, resolved) = latest
        .into_iter()
        .next()
        .map(|r| {
            (
                r.model_version.unwrap_or_default(),
                r.tf_snapshot_id.unwrap_or_default(),
                // E5b-2c: the thresholds travel with the run that applied them.
                // THIS is why the resolved ensemble is on the run row rather
                // than looked up from the registry — a correction pass has only
                // the lake in scope, so a registry lookup is not available to
                // it, and re-reading today's config would re-cluster yesterday's
                // scores under a threshold that was never applied to them.
                r.resolved_ensemble.map(|v| v.to_string()),
            )
        })
        .ok_or_else(|| anyhow::anyhow!("no prior run to correct; run a full run first"))?;

    write_run_row(
        session,
        config,
        run_id,
        run_at,
        // The DECLARED mode, not the kind's name. `runs.mode` carries an
        // enumeration — `er_schema::model::RUN_MODES`, declared on the
        // registry's `enum_map` and repeated in the entity's own description —
        // and `correct` was never a member of it. A row saying `correct` is an
        // undeclared value in a constrained column: nothing enforced it, so it
        // sat there, and the one function that maps a run's mode to a rebuild
        // reason (`er_versions::rebuild_reason_for`) could never match it. The
        // job KIND is still `correct`; only the ledger's mode moves.
        er_versions::MODE_CORRECTION_PASS,
        &model_version,
        &tf_snapshot_id,
        None,
        None,
        Some(er_versions::REBUILD_CORRECTION_PASS),
        resolved.as_deref(),
    )?;
    Ok((model_version, tf_snapshot_id))
}
/// The "apply staged corrections" pass (`er correct`; the data-plane op behind a
/// `run_all_incremental { skip_ingest: true }` job): re-run reconcile
/// (assertion-adjusted) → golden → reviews over the EXISTING `match_scores`, so
/// drained assertions / unmerges take effect WITHOUT re-ingesting or re-scoring.
/// The `runs` row is mode `correct`, reusing the model identity of the latest
/// run (the corpus was scored against it).
///
/// # Errors
/// Returns an error if there is no prior run to correct (nothing has been scored
/// yet); otherwise propagates the reconcile / golden / lake errors.
pub fn run_correct(session: &Session, config: &Config, run_id: &str, run_at: &str) -> Result<()> {
    run_correct_observed(session, config, run_id, run_at, &NoopObserver)
}

/// [`run_correct`] with a [`StageObserver`]; the stage groups mirror the
/// `correct` DAG's task vocabulary (init, reconcile, assemble, finish).
///
/// # Errors
/// As [`run_correct`].
pub fn run_correct_observed(
    session: &Session,
    config: &Config,
    run_id: &str,
    run_at: &str,
    observer: &dyn StageObserver,
) -> Result<()> {
    observed(session, observer, "init", || {
        stage_correct_init(session, config, run_id, run_at).map(|_| ())
    })?;
    observed(session, observer, "reconcile", || {
        run_reconcile(session, config, run_id, run_at)?;
        Ok(())
    })?;
    observed(session, observer, "assemble", || {
        run_golden(session, config, run_at)?;
        write_reviews(session, config, run_id, run_at)?;
        Ok(())
    })?;
    observed(session, observer, "finish", || {
        write_run_end(session, run_id, run_at)?;
        Ok(())
    })?;
    Ok(())
}

/// What `run_train` needs: the base settings TEMPLATE (comparison + blocking
/// structure — training fits m/u/prior onto it), the training blocking rules
/// (deterministic for the prior, EM for the sessions), and the identity to stamp
/// the exported model + TF snapshot with.
pub struct TrainInputs<'a> {
    pub template_settings_json: &'a str,
    pub deterministic_rules: &'a [String],
    pub em_rules: &'a [String],
    pub recall: f64,
    pub u_max_pairs: f64,
    pub model_version: &'a str,
    pub tf_snapshot_id: &'a str,
    /// Known-match pairs to estimate `m` from, as `(rec_a_key, rec_b_key)`.
    ///
    /// **Matches only.** `estimate_m_from_pairwise_labels` reads no verdict
    /// column — its own module doc says "every pair treated as a match" — so a
    /// `no_match` pair in here is counted as agreement at whatever levels it
    /// disagrees on. That does not fail: it skews every `m` toward
    /// disagreement and moves every score the model will ever produce. The
    /// caller filters, and this field's name is the contract.
    ///
    /// Empty means train exactly as before — EM for `m`, random sampling for
    /// `u`. The label path only ever *replaces* `m`.
    pub match_labels: &'a [(String, String)],
    /// The lake's entity type: it chooses the standardized corpus training fits
    /// on. An account lake's is `acct_int_std_records` (#1369).
    pub entity_type: er_config::EntityType,
}

/// The standardized relation of an entity type: one lake holds one type, and an
/// account lake's corpus is its own relation.
#[must_use]
pub fn std_relation(entity_type: er_config::EntityType) -> &'static str {
    if entity_type.is_person() {
        "int_std_records"
    } else {
        "acct_int_std_records"
    }
}

/// Export the frozen term-frequency snapshot the trained model scores against
/// (`model_version, tf_snapshot_id, column_name, value, tf_value`) — the CSV
/// shape [`build_frozen_tf_tables`](crate::run_match) reads back. One row per
/// (TF column, value); a model with no TF columns writes just the header. Uses
/// DuckDB `COPY` so value quoting is the engine's problem, not ours.
fn export_tf_snapshot(
    session: &Session,
    tf_columns: &[String],
    tf_prefix: &str,
    handles: &[dedupe_core::session::TableHandle],
    model_version: &str,
    tf_snapshot_id: &str,
    out_tf: &Path,
) -> Result<()> {
    let path = out_tf.to_string_lossy();
    if tf_columns.is_empty() {
        std::fs::write(
            out_tf,
            "model_version,tf_snapshot_id,column_name,value,tf_value\n",
        )?;
        return Ok(());
    }
    let mut selects = Vec::with_capacity(tf_columns.len());
    for col in tf_columns {
        let handle = handles
            .iter()
            .find(|h| h.columns.iter().any(|c| c == col))
            .ok_or_else(|| anyhow::anyhow!("no TF table materialized for column {col:?}"))?;
        selects.push(format!(
            "select '{mv}' as model_version, '{snap}' as tf_snapshot_id, '{col}' as column_name, \
             cast(\"{col}\" as varchar) as value, cast(\"{tfp}{col}\" as varchar) as tf_value \
             from {phys}",
            mv = esc(model_version),
            snap = esc(tf_snapshot_id),
            col = esc(col),
            tfp = esc(tf_prefix),
            phys = handle.physical,
        ));
    }
    session.execute_batch(&format!(
        "COPY ({}) TO '{}' (HEADER, DELIMITER ',')",
        selects.join("\nUNION ALL\n"),
        esc(&path),
    ))?;
    Ok(())
}

/// S4.3.2 training (`er train`): fit a match model on the lake's
/// `int_std_records` and write BOTH artifacts a later `full` match freezes
/// against — the trained settings JSON (`out_model`) and the TF snapshot CSV
/// (`out_tf`), stamped with `model_version` / `tf_snapshot_id`. The comparison +
/// blocking STRUCTURE comes from the template; EM fits the parameters (the EM
/// estimator itself is dedupe-core's, bit-parity-proven). Registering the model
/// in a registry and promoting it is the control-plane's job; this is the
/// data-plane step.
///
/// # Errors
/// Propagates the model-load / linker / training / export / save errors.
/// What a training run is willing to say about its own confidence.
///
/// `EmSessionResult.converged` has been returned by `Linker::train` since EM
/// landed and inspected by **nothing** — `run_train` discarded the whole
/// `TrainOutcome`, and the only reader anywhere was `dedupe-cli`'s progress
/// print. So a model trained from a session that hit the iteration cap without
/// settling was activated, scored a corpus and looked exactly like one that
/// converged on the second step.
///
/// Non-convergence is not a failure and must not read as one: EM stopping at
/// the cap still produces usable parameters, and refusing the model would be
/// worse than shipping it. It is a *confidence* statement, which is why it
/// travels as a counter on the task rather than as an error.
#[derive(Debug, Clone, Default)]
pub struct TrainReport {
    /// One per EM session — one session per `em_rules` entry.
    pub sessions: usize,
    /// The blocking rules whose session hit the cap without converging.
    pub not_converged: Vec<String>,
    /// Iterations the slowest session took, so "converged" can be read as
    /// "converged quickly" or "only just".
    pub max_iterations: usize,
    /// Each session's convergence trace, `(blocking rule, change per step)`:
    /// how fast the parameters settled, which a single "converged" cannot say
    /// (#1526).
    pub convergence: Vec<(String, Vec<f64>)>,
    /// Levels whose m or u is the built-in default because training measured
    /// nothing for them, as `comparison / level (m and u)` lines.
    ///
    /// Not a failure either, and for the same reason as `not_converged`: the
    /// default is a considered prior for the level's position in the ladder, and
    /// a model carrying one is still usable. It is a *provenance* statement —
    /// which parameters describe this corpus and which describe an assumption —
    /// and it is worth carrying because nothing else distinguishes them. The
    /// saved model looks identical either way.
    pub defaulted_levels: Vec<String>,
    /// Bits of evidence this model accumulates when every field agrees as
    /// strongly as it can.
    ///
    /// The number `er-compile` has to *assume* when it builds a model from a
    /// config with no training behind it, where it is one global constant
    /// (`CompileOptions::full_agreement_bits`) calibrated on the person
    /// reference model. Training is the only thing that can measure it, so the
    /// measurement travels with the report.
    pub full_agreement_bits: f64,
    /// Each field's share of `full_agreement_bits`, as `email 12.7 bits` lines
    /// — the "implied bits per field" that says how the model ranks its
    /// evidence, measured rather than declared by weights.
    pub bits_per_field: Vec<String>,
}

/// How far the measured scale may sit from the compiled assumption before the
/// report says so, as a ratio in either direction.
///
/// 2.0 is taken from the evidence that set the constant rather than invented:
/// `DEFAULT_FULL_AGREEMENT_BITS`' own grid search over `base_10` found 55–60
/// bits reproduced the committed clustering exactly, 20 bits under-merged (18
/// clusters where there are 10) and 120 over-merged (9). Both failures are
/// roughly a factor of two or three out, and inside a factor of two nothing went
/// wrong — so that is where saying something starts to be useful rather than
/// noisy.
const SCALE_DIVERGENCE_FACTOR: f64 = 2.0;

impl TrainReport {
    /// Every session settled.
    #[must_use]
    pub fn converged(&self) -> bool {
        self.not_converged.is_empty()
    }

    /// Every level's m and u came from this corpus.
    #[must_use]
    pub fn fully_measured(&self) -> bool {
        self.defaulted_levels.is_empty()
    }

    /// The compiled assumption this corpus does not support, if it does not.
    ///
    /// `Some(assumed)` when the measured scale is more than
    /// `SCALE_DIVERGENCE_FACTOR` away in either direction — too quiet and no
    /// cluster forms, too loud and distinct records merge, which is the more
    /// expensive of the two.
    #[must_use]
    pub fn scale_divergence(&self) -> Option<f64> {
        let assumed = er_compile::CompileOptions::default().full_agreement_bits;
        if assumed <= 0.0 || self.full_agreement_bits <= 0.0 {
            return None;
        }
        let ratio = self.full_agreement_bits / assumed;
        // A NaN measurement passes the `<= 0.0` guard above and is in no
        // range; it is "not measured", never "diverged".
        let in_band = (1.0 / SCALE_DIVERGENCE_FACTOR..=SCALE_DIVERGENCE_FACTOR).contains(&ratio);
        (!in_band && !ratio.is_nan()).then_some(assumed)
    }
}

/// Train a model and report what training was willing to claim about itself.
///
/// # Errors
/// Propagates linker setup, the training pass, the TF export and the save.
pub fn run_train(
    session: &Session,
    inputs: &TrainInputs,
    out_model: &Path,
    out_tf: &Path,
) -> Result<TrainReport> {
    let settings = er_match::load_model(inputs.template_settings_json)?;
    let corpus = std_relation(inputs.entity_type);
    let input = session.register_lake_table(corpus, corpus)?;
    let mut linker = dedupe_core::linker::Linker::new(session, settings, &input)
        .map_err(|e| anyhow::anyhow!("linker setup: {e}"))?;
    let outcome = linker
        .train(&dedupe_core::linker::TrainConfig {
            deterministic_rules: inputs.deterministic_rules.to_vec(),
            recall: inputs.recall,
            u_max_pairs: inputs.u_max_pairs,
            em_rules: inputs.em_rules.to_vec(),
        })
        .map_err(|e| anyhow::anyhow!("train: {e}"))?;
    let mut report = TrainReport {
        sessions: outcome.em_sessions.len(),
        not_converged: outcome
            .em_sessions
            .iter()
            .filter(|s| !s.converged)
            .map(|s| s.blocking_rule.clone())
            .collect(),
        max_iterations: outcome
            .em_sessions
            .iter()
            .map(|s| s.iterations.len())
            .max()
            .unwrap_or(0),
        convergence: outcome
            .em_sessions
            .iter()
            .map(|s| (s.blocking_rule.clone(), s.step_changes()))
            .collect(),
        // Filled in below, once the model is final: the label pass can still
        // supply `m` for a level EM never observed, so reading it here would
        // report a fallback that the next few lines go on to remove. The scale
        // moves with those same parameters, so it waits too.
        defaulted_levels: Vec::new(),
        full_agreement_bits: 0.0,
        bits_per_field: Vec::new(),
    };
    if !report.converged() {
        eprintln!(
            "train: {} of {} EM session(s) hit the iteration cap without converging: {}",
            report.not_converged.len(),
            report.sessions,
            report.not_converged.join(", ")
        );
    }

    // Export the TF snapshot BEFORE consuming the linker for the model.
    let tf_columns = linker.settings_ref().tf_columns();
    let tf_prefix = linker.settings_ref().tf_prefix.clone();
    export_tf_snapshot(
        session,
        &tf_columns,
        &tf_prefix,
        linker.tf_tables_ref(),
        inputs.model_version,
        inputs.tf_snapshot_id,
        out_tf,
    )?;

    // Captured before `into_model` consumes the linker: the label pass needs
    // the same concat relation and frozen TF tables the EM pass used, or it
    // would compute comparison vectors against a different corpus than the one
    // the model was trained on.
    let uid_column = linker.settings_ref().unique_id_column.clone();
    let concat = linker.concat_ref().clone();
    let tf_tables = linker.tf_tables_ref().to_vec();
    let mut model = linker.into_model();

    if !inputs.match_labels.is_empty() {
        let labels = stage_match_labels(session, &uid_column, inputs.match_labels)?;
        // Only `m` is replaced — `u` and the prior come from the EM/sampling
        // pass above and are untouched, which is why this runs *after* training
        // rather than instead of it. A tenant's verdicts are better evidence
        // for "how often do matching records agree on this field" than EM's
        // own guess; they say nothing about how often random records agree.
        dedupe_core::training::m_from_labels::estimate_m_from_pairwise_labels(
            session, &mut model, &concat, &tf_tables, &labels,
        )
        .map_err(|e| anyhow::anyhow!("m from labels: {e}"))?;
    }

    // Now that the model is final — EM, u-sampling and any label pass all
    // applied — record which parameters are still the built-in defaults.
    report.defaulted_levels = model
        .defaulted_levels()
        .iter()
        .map(dedupe_core::model::DefaultedLevel::describe)
        .collect();
    if !report.fully_measured() {
        eprintln!(
            "train: {} level(s) kept a built-in default because training measured nothing \
             for them: {}",
            report.defaulted_levels.len(),
            report.defaulted_levels.join(", ")
        );
    }

    let agreement = model.full_agreement_bits();
    report.full_agreement_bits = agreement.total_bits;
    report.bits_per_field = agreement
        .per_field
        .iter()
        .map(|f| format!("{} {:.1} bits", f.comparison_name, f.bits))
        .collect();
    if let Some(assumed) = report.scale_divergence() {
        // Worth a warning because the compiled and trained models are used
        // interchangeably as a tenant's active version: a config published
        // before training carries the assumed scale, and a model trained
        // afterwards carries this one. A large gap means the thresholds chosen
        // against one do not mean the same thing against the other.
        eprintln!(
            "train: this corpus supports {:.1} bits of evidence at full agreement, but a \
             compiled model assumes {assumed:.1} — thresholds calibrated against one scale do \
             not carry over to the other ({})",
            report.full_agreement_bits,
            report.bits_per_field.join(", ")
        );
    }

    model
        .save_to_json_file(out_model)
        .map_err(|e| anyhow::anyhow!("save trained model: {e}"))?;
    Ok(report)
}

/// Stage known-match pairs as a `<uid>_l` / `<uid>_r` table the m-estimator can
/// read.
///
/// A session temp table rather than a lake relation: these pairs are an input
/// to one training run, not tenant data, and persisting them would put a
/// snapshot of the label set in the lake where the next run would find it
/// stale. Batched inserts follow `__constraint_scope`'s precedent — a single
/// `VALUES (…), (…)` would be a SQL string megabytes wide on a large label set.
///
/// The estimator canonicalises each pair itself (`case when id_l < id_r`), so
/// the order rows go in does not matter here.
fn stage_match_labels(
    session: &Session,
    uid_column: &str,
    pairs: &[(String, String)],
) -> Result<dedupe_core::session::TableHandle> {
    let left = format!("{uid_column}_l");
    let right = format!("{uid_column}_r");
    session.execute_batch("drop table if exists __train_labels")?;
    session.execute_batch(&format!(
        "create temp table __train_labels(\"{left}\" varchar, \"{right}\" varchar)"
    ))?;
    const BATCH: usize = 1_000;
    for chunk in pairs.chunks(BATCH) {
        let rows: Vec<String> = chunk
            .iter()
            .map(|(a, b)| format!("('{}', '{}')", esc(a), esc(b)))
            .collect();
        session.execute_batch(&format!(
            "insert into __train_labels values {}",
            rows.join(", ")
        ))?;
    }
    Ok(dedupe_core::session::TableHandle {
        templated: "__train_labels".to_string(),
        physical: "__train_labels".to_string(),
        columns: vec![left, right],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(key: &str, entity: Option<&str>, band: &str) -> ResolveCandidate {
        ResolveCandidate {
            record_key: key.to_string(),
            entity_id: entity.map(str::to_string),
            match_probability: 0.0,
            confidence: 0,
            band: band.to_string(),
            evidence: serde_json::Value::Null,
        }
    }

    #[test]
    fn resolve_decision_is_ambiguous_only_across_entities() {
        assert_eq!(decide(&[]), "reject");
        // Two strong candidates in ONE entity: a clean merge.
        let one = [
            cand("a:1", Some("E1"), "auto_merge"),
            cand("a:2", Some("E1"), "auto_merge"),
        ];
        assert_eq!(decide(&one), "auto_merge");
        // In two entities: the record would merge into either.
        let two = [
            cand("a:1", Some("E1"), "auto_merge"),
            cand("a:2", Some("E2"), "auto_merge"),
        ];
        assert_eq!(decide(&two), "ambiguous");
        // An unreconciled strong candidate is its own entity.
        let loose = [
            cand("a:1", Some("E1"), "auto_merge"),
            cand("a:3", None, "auto_merge"),
        ];
        assert_eq!(decide(&loose), "ambiguous");
        // A second entity only in review does not make it ambiguous.
        let review = [
            cand("a:1", Some("E1"), "auto_merge"),
            cand("a:2", Some("E2"), "review"),
        ];
        assert_eq!(decide(&review), "auto_merge");
        assert_eq!(decide(&[cand("a:2", Some("E2"), "review")]), "review");
    }

    #[test]
    fn prior_fingerprint_only_treats_the_absent_runs_relation_as_empty() {
        assert!(!is_missing_table(
            "Catalog Error: Scalar Function with name missing_fn does not exist!",
            "runs"
        ));
        let session = Session::open_in_memory(SessionOptions::deterministic()).unwrap();
        session.execute_batch("ATTACH ':memory:' AS lake").unwrap();
        assert!(prior_fingerprint(&session).unwrap().is_none());

        session
            .execute_batch(
                "CREATE TABLE \"lake\".\"main\".\"dependency\" (id VARCHAR); \
                 CREATE VIEW \"lake\".\"main\".\"runs\" AS SELECT * FROM \"lake\".\"main\".\"dependency\"; \
                 DROP TABLE \"lake\".\"main\".\"dependency\";",
            )
            .unwrap();
        let error = prior_fingerprint(&session).unwrap_err();
        assert!(format!("{error:#}").contains("dependency"), "{error:#}");
    }

    fn report_at(bits: f64) -> TrainReport {
        TrainReport {
            full_agreement_bits: bits,
            ..TrainReport::default()
        }
    }

    /// The divergence test is a ratio in BOTH directions, and quiet inside a
    /// factor of two.
    ///
    /// Both halves matter and for different reasons. Too loud is the expensive
    /// failure — `DEFAULT_FULL_AGREEMENT_BITS`' grid search found 120 bits
    /// merging distinct people — but too quiet is the one a tenant is more
    /// likely to hit without noticing, because it produces no clusters rather
    /// than wrong ones, and an empty result reads as "no duplicates" rather
    /// than as a miscalibration.
    #[test]
    fn scale_divergence_speaks_in_both_directions_and_not_in_between() {
        let assumed = er_compile::CompileOptions::default().full_agreement_bits;

        // Inside a factor of two: nothing to say. 31 bits is what the committed
        // `fake_1000` model actually measures, so this is the real-data case —
        // different from the assumption, not differently *calibrated*.
        assert_eq!(report_at(31.0).scale_divergence(), None, "31 of 60");
        assert_eq!(report_at(assumed).scale_divergence(), None, "exactly 60");
        assert_eq!(report_at(assumed * 1.9).scale_divergence(), None, "1.9x");
        assert_eq!(report_at(assumed / 1.9).scale_divergence(), None, "1/1.9x");

        // Outside it, both ways. 21.8 is the committed ACCOUNT model, which is
        // the case that prompted this: it compiles at 60 and measures 21.8.
        assert_eq!(
            report_at(21.8).scale_divergence(),
            Some(assumed),
            "the account reference model is 2.75x quieter than the assumption"
        );
        assert_eq!(
            report_at(assumed * 2.5).scale_divergence(),
            Some(assumed),
            "and a model far louder than assumed is the dangerous direction"
        );

        // A model with no measurable scale says nothing rather than claiming a
        // divergence from zero — `0.0` is the pre-measurement initial value, so
        // reporting on it would fire on every run that failed before training.
        assert_eq!(report_at(0.0).scale_divergence(), None, "unmeasured");
        assert_eq!(report_at(-5.0).scale_divergence(), None, "nonsensical");
    }
}

#[cfg(test)]
mod resolve_prefilter_tests {
    use super::{rewrite_rule_aliases, rule_columns, symmetric_key};

    #[test]
    fn symmetric_rules_yield_their_key_and_others_do_not() {
        assert_eq!(
            symmetric_key(r#"l."email" = r."email""#).as_deref(),
            Some(r#"l."email""#)
        );
        assert_eq!(
            symmetric_key("SUBSTRING(l.family_name, 1, 4) || '|' || l.addr_postal = SUBSTRING(r.family_name, 1, 4) || '|' || r.addr_postal").as_deref(),
            Some("SUBSTRING(l.family_name, 1, 4) || '|' || l.addr_postal")
        );
        // Not mirrored, a range, two equalities, an `=` inside a literal only.
        assert_eq!(symmetric_key("l.a = r.b"), None);
        assert_eq!(symmetric_key("l.a <= r.a"), None);
        assert_eq!(symmetric_key("l.a = r.a and l.b = r.b"), None);
        assert_eq!(
            symmetric_key("l.a || 'x=y' = r.a || 'x=y'").as_deref(),
            Some("l.a || 'x=y'")
        );
    }

    #[test]
    fn rule_columns_lists_what_the_prefilter_reads() {
        let cols: Vec<String> = rule_columns(
            "SUBSTRING(l.family_name, 1, 4) || '|' || l.addr_postal = SUBSTRING(r.family_name, 1, 4) || '|' || r.\"addr_postal\" and l.\"email\" = 'l.x'",
        )
        .into_iter()
        .collect();
        assert_eq!(cols, ["addr_postal", "email", "family_name"]);
    }

    /// #1429: the corpus prefilter renames exactly the rule's table aliases.
    #[test]
    fn rule_aliases_are_renamed_and_nothing_else() {
        let cases = [
            (r#"l."email" = r."email""#, r#"__c."email" = __p."email""#),
            (
                "SUBSTRING(l.family_name, 1, 4) || '|' || l.addr_postal = SUBSTRING(r.family_name, 1, 4) || '|' || r.addr_postal",
                "SUBSTRING(__c.family_name, 1, 4) || '|' || __c.addr_postal = SUBSTRING(__p.family_name, 1, 4) || '|' || __p.addr_postal",
            ),
            // A literal, a longer identifier and a quoted alias are not aliases.
            (
                "l.x = 'l.r.' and col.y = r.y and \"l\".z = r.z",
                "__c.x = 'l.r.' and col.y = __p.y and \"l\".z = __p.z",
            ),
        ];
        for (rule, expected) in cases {
            assert_eq!(rewrite_rule_aliases(rule, "__c", "__p"), expected, "{rule}");
        }
    }
}
