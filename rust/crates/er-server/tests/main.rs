//! The ONE test binary for this crate. Every file in `tests/` is a module of it
//! rather than a target of its own.
//!
//! Why: sccache cannot cache a final link (it reports these as
//! `Non-cacheable reasons: crate-type`), so each test target is compiled and
//! linked uncached on every run of every CI job — and each one statically links
//! bundled DuckDB. This crate alone was 49 of the workspace's ~147.
//!
//! It also buys parallelism that `cargo test` could not give before: cargo runs
//! one test BINARY at a time, so these ran strictly in series. As modules of a
//! single binary they are threads in one process, which is only safe because
//! each Postgres test owns its own database (see `common::fresh_db`). That is
//! the overlap `cargo nextest` was meant to provide, without its
//! process-per-test cost — measured slower here, see the `test` job in
//! .github/workflows/rust.yml.
//!
//! `autotests = false` in Cargo.toml is what stops cargo re-discovering each
//! file as its own target. Files keep their paths, so every `include_str!`
//! relative to them still resolves.
//!
//! To run one file's tests: `cargo test -p er-server --test main <name>`,
//! e.g. `... --test main pg_tags`.

mod common;

mod acct_read;
mod attempt_protocol_compat;
mod bedrock;
mod control_tasks_no_engine;
mod dag_assembly;
mod dag_task_coverage;
mod db_per_test;
mod dispatch;
mod dispatch_coverage;
mod egress_guard;
mod executor_harness;
mod export_write;
mod fake_pod_api;
mod http;
mod immutable_deliveries;
mod mcp_manifest;
mod merge_plans_events;
mod mock_contract;
mod multicall;
mod no_second_executor;
mod pg_account_engine;
mod pg_activation_work_order;
mod pg_ai_public_api;
mod pg_ai_review;
mod pg_ai_settings;
mod pg_ai_usage;
mod pg_allowance_ingress;
mod pg_apply_corrections_dag;
mod pg_approval;
mod pg_audit;
mod pg_auth;
mod pg_boot_multi_dataset;
mod pg_browser_ai_settings;
mod pg_browser_assistant;
mod pg_browser_config;
mod pg_browser_config_dictionaries;
mod pg_browser_config_exchange;
mod pg_browser_datasets;
mod pg_browser_google;
mod pg_browser_jobs;
mod pg_browser_password;
mod pg_browser_sources_audit;
mod pg_browser_tour;
mod pg_browser_workspace;
mod pg_browser_workspace_entry;
mod pg_bulk_upload;
mod pg_clear_endpoint;
mod pg_config;
mod pg_config_assist;
mod pg_config_pin;
mod pg_config_rollback;
mod pg_connections;
mod pg_connections_generic;
mod pg_connector;
mod pg_constraint_parity;
mod pg_contact_submissions;
mod pg_control_pin;
mod pg_cost_roll;
mod pg_customer_rules;
mod pg_dataset_bindings;
mod pg_dataset_concurrency;
mod pg_dataset_config;
mod pg_dataset_isolation;
mod pg_dataset_scoped_keys;
mod pg_dataset_sweep;
mod pg_datasets;
mod pg_ddl_log;
mod pg_delivery_ordering;
mod pg_delivery_provenance;
mod pg_delivery_replay;
mod pg_dispatcher_recovery;
mod pg_dispatcher_sigkill;
mod pg_drain;
mod pg_drain_dispatcher;
#[cfg(feature = "disposable-proof")]
mod pg_duckfleet_task;
mod pg_e2e;
mod pg_entity_events;
mod pg_entity_links;
mod pg_env_filter;
mod pg_export_profile_acct_dag;
mod pg_exports;
mod pg_foreign_adoption;
mod pg_golden_read;
mod pg_golden_routes_acct;
mod pg_history;
mod pg_http;
mod pg_ignore_words;
mod pg_imports;
mod pg_index_reconciliation;
mod pg_job_failure;
mod pg_key_telemetry;
mod pg_labels;
mod pg_lake_catalog_schema;
mod pg_launch_proof;
mod pg_lead_convert;
mod pg_lexicon;
mod pg_lock_safe;
mod pg_mass_update;
mod pg_merge_apply;
mod pg_merge_group;
mod pg_merge_preview_acct_dag;
mod pg_merge_preview_api;
mod pg_merge_preview_dag;
mod pg_merge_restore;
mod pg_migrate_plan;
mod pg_migrate_tenants;
mod pg_model_per_dataset;
mod pg_model_registry;
mod pg_narrative_enrich;
mod pg_operational;
mod pg_orgs;
mod pg_param_types;
mod pg_persisted_topology;
mod pg_protect_master;
mod pg_provision;
mod pg_provision_nonsuperuser;
mod pg_provision_postgres;
mod pg_publish;
mod pg_publish_atomic;
mod pg_publish_per_dataset;
mod pg_purge;
mod pg_readiness_reads;
mod pg_record_delete;
mod pg_record_overlays;
mod pg_record_verify;
mod pg_remote_attempt_fence;
mod pg_result_delivery;
mod pg_row_decoding;
mod pg_run_all_dag;
mod pg_run_all_pipeline;
mod pg_s3_ingest;
mod pg_s3_ingress_bindings;
mod pg_sample_dataset;
mod pg_satoken;
mod pg_scheduler_tick;
mod pg_schedules;
mod pg_schema_contract;
mod pg_schema_coverage;
mod pg_schema_finish;
mod pg_schema_race;
mod pg_schema_replay;
mod pg_segment_export;
mod pg_segments;
mod pg_serial;
mod pg_sf_delegated_auth;
mod pg_source_analysis;
mod pg_source_ranks;
mod pg_staff_console;
mod pg_steward;
mod pg_survivorship_suggest;
mod pg_tags;
mod pg_task_instances;
mod pg_train;
mod pg_train_acct_dag;
mod pg_two_version;
mod pg_unmatch;
mod pg_unmerge;
mod pg_upsert_apply;
mod pg_web_identities;
mod pg_web_impersonation;
mod pg_web_invitations;
mod pg_web_members;
mod pg_web_migrate;
mod pg_web_password;
mod pg_web_session;
mod pg_web_signup;
mod pg_webhook_catalog;
mod pg_webhook_dataset_scope;
mod pg_webhook_deliver;
mod pg_webhooks;
mod profile;
mod profile_value_gate;
mod response_envelopes;
mod run_snapshot_read;
mod s3_delivery;
mod salesforce_mock;
mod settle_consequences;
mod telemetry_secrets;
mod telemetry_trace_continuation;
mod wire_serialization;
mod writeback_proposals;
