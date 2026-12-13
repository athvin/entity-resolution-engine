//! `er-server` binary: bind and serve the control-plane router (P3), or run one
//! of the deployment commands and exit:
//!
//! - `migrate` — ensure the control-plane schema (baseline + reconciler) and
//!   install the DDL-ledger event triggers; the web-api pod's init container,
//!   and the one-off master-DSN run the ledger install needs.
//! - `migrate-contract --expect-image-digest DIGEST` — after old pods retire,
//!   refuse older/unknown active workers, then apply contract fixups and validate
//!   deferred constraints.
//! - `migrate-web` — upgrade the web schema using `ERWEB_DATABASE_URL` and
//!   its existing Drizzle journal.
//! - `migrate-tenants [--plan] [--timeout-secs N]` — plan every lake read-only,
//!   or enqueue one low-priority `lake_migrate` job per active dataset, wait for
//!   the dispatcher, and print the per-dataset report. Busy datasets defer;
//!   breaking and errored lakes fail the hook.
//! - `install-extensions --dir PATH` — populate a DuckDB extension directory to
//!   bake into the image. Build-time only; see below.
//!
//! # One binary, three names
//!
//! This binary is a **multicall**: invoked as `er` it is the pipeline CLI, and
//! as `er-dispatcher` it is the standalone dispatcher daemon. The image ships
//! this one executable plus two symlinks, because each of the three used to be
//! its own binary statically linking its own copy of DuckDB — the image paid
//! for DuckDB three times, and only one of the three was ever the entrypoint.
//!
//! Dispatch is on `argv[0]`, which keeps every documented invocation working
//! unchanged (`er ingest …`, `er-server migrate`, `er-dispatcher`) and needs no
//! chart change. All three `[[bin]]` targets still build for local use.
//!
//! The `er` arm runs **before** the tokio runtime starts: the pipeline CLI is
//! synchronous (DuckDB is), and entering it from inside a runtime would put
//! blocking DuckDB work on a reactor thread.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    // `exec-task`: the pod-side verb is synchronous (it owns its own
    // current-thread runtimes), so it also must not run inside the runtime.
    if program_name(&args) != "er" && args.get(1).map(String::as_str) == Some("exec-task") {
        // The guard is bound rather than dropped, so it lives as long as the
        // verb — and this is the flush point, now that there is an exporter.
        // `exec_task::run` funnels all eleven of its early returns through one
        // wrapper, and a pod exits immediately after its last span, so the tail
        // of every run — including every failure, which is the part worth
        // having — depends on flushing here.
        //
        // The flush cannot be left to `Drop`: `process::exit` does not run
        // destructors, so the guard going out of scope here never happens. That
        // is the whole reason this is three statements rather than one.
        let telemetry = er_obs::init(er_obs::Role::Task);
        let code = er_server::exec_task::run(&args[2..]);
        telemetry.force_flush();
        std::process::exit(code);
    }
    // `api-check <base.json> <candidate.json> [--strict]`: the API launch gate's
    // comparison (#658), file against file. It lives in this binary because
    // the deploy job already pulls the er-api image by digest and has no Rust
    // toolchain: the gate runs the same `breaking_changes` the PR-time advisory
    // check does, rather than a second implementation of it.
    if program_name(&args) != "er" && args.get(1).map(String::as_str) == Some("api-check") {
        std::process::exit(er_server::api_check::run(&args[2..]));
    }
    // `er`: synchronous, so it must not run inside the runtime. Note that this
    // arm has no tokio runtime at all, which is why `init` must never need one.
    if program_name(&args) == "er" {
        let _telemetry = er_obs::init(er_obs::Role::Cli);
        return er_cli::cli::run().map_err(|e| -> Box<dyn std::error::Error> {
            // anyhow's alternate formatter walks the source chain; `to_string`
            // alone would print only the outermost message.
            format!("{e:#}").into()
        });
    }
    // The API and the standalone dispatcher are the same executable under
    // different names, so the role cannot come from the file name alone.
    let role = if program_name(&args) == "er-dispatcher" {
        er_obs::Role::Dispatcher
    } else {
        er_obs::Role::Api
    };
    let _telemetry = er_obs::init(role);
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async_main(args))
}

/// The file name this process was invoked as, with no path and no `.exe`.
fn program_name(args: &[String]) -> String {
    args.first()
        .map(std::path::Path::new)
        .and_then(std::path::Path::file_stem)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

async fn async_main(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    if program_name(&args) == "er-dispatcher" {
        return er_server::dispatcher_bin::run().await;
    }
    match args.get(1).map(String::as_str) {
        Some("active-image-digests") => return active_image_digests(&args[2..]).await,
        Some("migrate") => return migrate(&args[2..]).await,
        Some("migrate-contract") => return migrate_contract(&args[2..]).await,
        Some("migrate-web") => {
            if args.len() != 2 {
                return Err("migrate-web takes no arguments".into());
            }
            let dsn = std::env::var("ERWEB_DATABASE_URL")
                .map_err(|_| "ERWEB_DATABASE_URL is required for migrate-web")?;
            let mut client = er_server::pg::connect(&dsn).await?;
            let applied = er_server::web_migrate::migrate(&mut client).await?;
            tracing::info!(applied, "erweb migrations applied");
            return Ok(());
        }
        Some("public-pricing") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&er_server::pricing::published_reference())?
            );
            return Ok(());
        }
        Some("contact") => return er_server::contact::operator_command(&args[2..]).await,
        Some("migrate-tenants") => return migrate_tenants(&args[2..]).await,
        Some("cost-roll") => {
            let report = er_server::cost_roll_main().await?;
            println!("{}", serde_json::to_string(&report)?);
            return Ok(());
        }
        Some("publish-workspace-assets") => {
            let [source, archive] = &args[2..] else {
                return Err(
                    "publish-workspace-assets requires SOURCE and ARCHIVE directories".into(),
                );
            };
            er_server::browser_assets::publish(source.as_ref(), archive.as_ref())?;
            return Ok(());
        }
        Some("install-extensions") => return install_extensions(&args[2..]),
        _ => {}
    }
    // Assemble every kind's DAG: a graph problem is a refusal to start, not a
    // log line (batch-orchestration-design §3.3).
    er_server::dags::verify_all();
    // Ensure the control-plane schema at boot (it "rides the API boot", as the
    // deploy chart documents, and the init container ran it first). ensure_schema
    // is advisory-locked, so the API and the dispatcher can both ensure it
    // concurrently without deadlock.
    let dsn = std::env::var("ER_PG_DSN").ok().filter(|d| !d.is_empty());
    if let Some(dsn) = &dsn {
        let mut client = er_server::pg::connect(dsn).await?;
        if let Err(e) = er_server::pg::ensure_schema(&mut client).await {
            tracing::error!(error = %er_server::errfmt::chain(&e), "er-server failed to start");
            return Err("the control-plane schema could not be ensured".into());
        }
        if !er_server::pg::ensure_event_triggers(&mut client).await? {
            tracing::warn!(
                "the DDL-ledger event triggers are not installed (requires superuser/rds_superuser); run `er-server migrate` with the master DSN"
            );
        }
    }

    let addr = std::env::var("ER_SERVER_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    // The first structured event in the workspace. The rest of the migration
    // off `eprintln!` is its own change; this one ships here so the subscriber
    // is proven end to end rather than assumed.
    tracing::info!(addr = %addr, "er-server listening");
    let mut state = er_server::state_from_env().await;
    if optional_addr("ER_BROWSER_ADDR").is_some() {
        state = state.with_web_ai(|key| std::env::var(key).ok());
    }
    if let Ok(key) = std::env::var("ERWEB_CREDENTIAL_KEY") {
        state = state.with_web_vault(&key)?;
    }
    let contact_worker = er_server::contact::spawn_worker(&state);
    // Drain on SIGTERM rather than dying mid-response: axum stops accepting and
    // finishes what it already took. The chart pairs this with a `preStop` sleep
    // (endpoint removal propagates asynchronously, so the pod is still being
    // routed to when the signal lands) and a grace period long enough to cover
    // the drain. See `er_server::shutdown` for why SIGINT is deliberately left
    // on its default handler.
    let mut listeners = Vec::new();
    if let Some(customer_addr) = optional_addr("ER_CUSTOMER_API_ADDR") {
        let customer = tokio::net::TcpListener::bind(&customer_addr).await?;
        tracing::info!(addr = %customer_addr, "customer API listening");
        listeners.push((customer, er_server::customer_api::app(state.clone())));
    }
    if let Some(addr) = optional_addr("ER_BROWSER_ADDR") {
        let dir = std::env::var("ER_BROWSER_STATIC_DIR")?;
        let origin = std::env::var("ER_BROWSER_ORIGIN")
            .or_else(|_| std::env::var("ERWEB_PUBLIC_BASE_URL"))?;
        let base = reqwest::Url::parse(&origin)?;
        if !matches!(base.scheme(), "http" | "https") || base.host().is_none() {
            return Err("the browser listener requires an HTTP or HTTPS origin".into());
        }
        let enabled = std::env::var("ERWEB_TOURS_ENABLED").unwrap_or_default();
        let config = er_server::browser_api::BrowserConfig {
            asset_dir: std::env::var_os("ER_BROWSER_ASSET_DIR").map(Into::into),
            origin: base.origin().ascii_serialization(),
            insecure_cookies: std::env::var("ERWEB_INSECURE_COOKIES").as_deref() == Ok("1"),
            tours: enabled == "1" || enabled.trim().eq_ignore_ascii_case("true"),
            fixture_tours: std::env::var("ERWEB_TEST_FIXTURES").as_deref() == Ok("1"),
            contact_intake: std::env::var("ERWEB_CONTACT_INTAKE_ENABLED").as_deref() == Ok("1"),
        };
        let app = er_server::browser_api::app(state.clone(), std::path::Path::new(&dir), config)?;
        let browser = tokio::net::TcpListener::bind(&addr).await?;
        tracing::info!(addr = %addr, "workspace browser API listening");
        listeners.push((browser, app));
    }
    listeners.push((listener, er_server::app(state)));
    futures_util::future::try_join_all(listeners.into_iter().map(
        |(listener, router)| async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(er_server::shutdown::on_sigterm())
                .await
        },
    ))
    .await?;
    if let Some(worker) = contact_worker {
        worker.abort();
    }

    Ok(())
}

fn optional_addr(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// `er-server active-image-digests`: distinct planning digests referenced by
/// active jobs, one per line for deploy preflight and template retention.
async fn active_image_digests(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if !args.is_empty() {
        return Err("active-image-digests takes no arguments".into());
    }
    let dsn = std::env::var("ER_PG_DSN").map_err(|_| "ER_PG_DSN is required")?;
    let client = er_server::pg::connect(&dsn).await?;
    let mut digests = std::collections::BTreeSet::new();
    for state in ["dispatching", "running", "canceling"] {
        for job in er_entities::job::read::list(&client, None, None, Some(state), 1000).await? {
            if let Some(digest) = job.image_digest {
                digests.insert(digest);
            }
        }
    }
    for digest in digests {
        println!("{digest}");
    }
    Ok(())
}

/// `er-server migrate [--plan [--json]] [--expect-additive]`: the control-plane
/// schema, then the event triggers.
///
/// Three modes, because a deploy gate and a boot want different things:
///
/// - bare — apply, as it has always done.
/// - `--plan` — report what WOULD be applied and write nothing. Exits 3 on a
///   breaking plan, 0 otherwise, so a preflight can branch (see
///   [`er_server::migrate_plan::Verdict::exit_code`]).
/// - `--expect-additive` — plan first, refuse without writing if the plan is
///   breaking, otherwise apply.
///
/// That last mode is not redundant with the refusal `ensure_schema` already
/// carries, and the difference is the whole reason this exists:
/// `ensure_schema` is six transactions, so by the time its phase-3 reconciler
/// refuses, the baseline replay and the `BeforeReconcile` fixups have
/// COMMITTED. Right for a boot — converge as far as is safe, then halt loudly —
/// and wrong for a gate, which must leave the store untouched when it says no.
// The `eprintln!`s in `migrate`, `migrate_tenants` and `install_extensions`
// are DELIBERATE and allowlisted in `structured_logging.rs`. These are operator
// CLI verbs: a human runs `er-server migrate` and reads the result on their
// terminal. Structured JSON is the right shape for a daemon whose output is
// shipped and queried, and the wrong shape for a sentence someone is about to
// read — the same reasoning that exempts `er-entity check` and `er … --json`.
// Everything in `async_main`, which is the daemon path, is `tracing`.
async fn migrate(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    // Parsed in the library so the refusal of an unknown flag is testable; see
    // `migrate_plan::parse_migrate_args` for why silent acceptance is the
    // behaviour being removed.
    let opts = er_server::migrate_plan::parse_migrate_args(args)?;

    let dsn = std::env::var("ER_PG_DSN").map_err(|_| "ER_PG_DSN is required for migrate")?;
    let mut client = er_server::pg::connect(&dsn).await?;

    if opts.plans() {
        let catalog = er_entities::catalog::catalog();
        let relations = er_entity_diff::postgres_relations(&catalog);
        let live = er_entity_diff::read_postgres_schema(&client, &relations).await?;
        let plan = er_entity_diff::plan_postgres_migration(&catalog, &live);
        let hash = er_server::migrate_plan::control_catalog_hash();
        let verdict = er_server::migrate_plan::verdict(&plan);

        if opts.json {
            println!("{}", er_server::migrate_plan::as_json(&plan, &hash));
        } else {
            print!("{}", er_server::migrate_plan::render(&plan, &hash));
        }

        // `--plan` stops here whatever the verdict. `--expect-additive` stops
        // only to refuse, and falls through to apply otherwise.
        if opts.plan_only || verdict == er_server::migrate_plan::Verdict::Breaking {
            std::process::exit(i32::from(verdict.exit_code()));
        }
    }

    if let Err(e) = er_server::pg::ensure_schema(&mut client).await {
        eprintln!("er-server migrate: {}", er_server::errfmt::chain(&e));
        return Err("the control-plane schema could not be migrated".into());
    }
    if er_server::pg::ensure_event_triggers(&mut client).await? {
        eprintln!("er-server: schema reconciled + DDL-ledger event triggers ensured");
    } else {
        eprintln!(
            "er-server: schema reconciled; DDL-ledger event triggers NOT installed \
             (requires superuser/rds_superuser) — run `er-server migrate` with the master DSN"
        );
    }
    Ok(())
}

async fn migrate_contract(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let [flag, expected] = args else {
        return Err("migrate-contract requires --expect-image-digest sha256:<64 hex>".into());
    };
    if flag != "--expect-image-digest"
        || expected
            .strip_prefix("sha256:")
            .is_none_or(|hex| hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("migrate-contract requires --expect-image-digest sha256:<64 hex>".into());
    }
    let dsn =
        std::env::var("ER_PG_DSN").map_err(|_| "ER_PG_DSN is required for migrate-contract")?;
    let mut client = er_server::pg::connect(&dsn).await?;
    if let Err(error) = er_server::pg::migrate_contract(&mut client, expected).await {
        eprintln!(
            "er-server migrate-contract: {}",
            er_server::errfmt::chain(&error)
        );
        return Err("the post-retire schema contract could not be applied".into());
    }
    eprintln!("er-server: post-retire schema contract applied and constraints validated");
    Ok(())
}

/// `er-server migrate-tenants [--plan] [--timeout-secs N]`: plan or apply the
/// per-dataset sweep. Planning is read-only; applying defers busy datasets.
async fn migrate_tenants(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut timeout_secs: u64 = 1800;
    let mut plan_only = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--plan" => plan_only = true,
            "--timeout-secs" => {
                timeout_secs = it
                    .next()
                    .ok_or("--timeout-secs needs a value")?
                    .parse()
                    .map_err(|_| "--timeout-secs must be a whole number of seconds")?;
            }
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let dsn =
        std::env::var("ER_PG_DSN").map_err(|_| "ER_PG_DSN is required for migrate-tenants")?;
    let client = er_server::pg::connect(&dsn).await?;
    if plan_only {
        let report = er_server::schema::plan_tenant_migrations(&client).await?;
        print!("{}", er_server::schema::render_report(&report));
        let failed = report.iter().filter(|row| row.failed()).count();
        if failed > 0 {
            return Err(
                format!("{failed} tenant(s) have a breaking or unreadable lake plan").into(),
            );
        }
        return Ok(());
    }
    let jobs = er_server::schema::enqueue_tenant_migrations(&client).await?;
    eprintln!(
        "er-server migrate-tenants: {} active dataset(s) enqueued at lake catalog {}",
        jobs.len(),
        &er_server::schema::lake_catalog_hash()[..12]
    );
    let report = er_server::schema::wait_for_tenant_migrations(
        &client,
        &jobs,
        std::time::Duration::from_secs(timeout_secs),
    )
    .await?;
    print!("{}", er_server::schema::render_report(&report));
    let failed = report.iter().filter(|r| r.failed()).count();
    if failed > 0 {
        return Err(format!("{failed} tenant(s) did not reconcile").into());
    }
    Ok(())
}

/// `er-server install-extensions --dir PATH`: populate a DuckDB extension
/// directory, for the image build to bake in.
///
/// This runs from **this** binary on purpose. Extension binaries are keyed by
/// the exact DuckDB version and platform
/// (`<dir>/v<version>/<platform>/<name>.duckdb_extension`), so a directory built
/// by a `duckdb` CLI of a different version, or on a different platform, is
/// silently ignored at runtime — DuckDB would just autoinstall over the network
/// again and the bake would look like it worked. Installing through the same
/// statically-linked DuckDB that will later read the directory removes that
/// whole failure mode, and a `duckdb` version bump cannot leave the two out of
/// step.
///
/// Needs network egress; it is a build-time step, not a runtime one.
fn install_extensions(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut dir: Option<String> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dir" => dir = Some(it.next().ok_or("--dir needs a value")?.clone()),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let dir = dir.ok_or("--dir is required (where to write the extension binaries)")?;
    std::fs::create_dir_all(&dir)?;

    let conn = duckdb::Connection::open_in_memory()?;
    conn.execute_batch(&format!(
        "SET extension_directory = '{}';",
        dir.replace('\'', "''")
    ))?;
    for ext in dedupe_core::session::BAKED_EXTENSIONS {
        // The list is a compile-time constant of bare identifiers, so this
        // interpolation cannot carry anything but one of those names.
        conn.execute_batch(&format!("INSTALL {ext};"))
            .map_err(|e| format!("installing the {ext} extension into {dir}: {e}"))?;
        // Load it too: an INSTALL that wrote an unusable file should fail the
        // build, not the first query in production.
        conn.execute_batch(&format!("LOAD {ext};"))
            .map_err(|e| format!("loading the freshly installed {ext} from {dir}: {e}"))?;
        eprintln!("er-server install-extensions: {ext}");
    }
    eprintln!(
        "er-server install-extensions: {} extension(s) in {dir}",
        dedupe_core::session::BAKED_EXTENSIONS.len()
    );
    Ok(())
}
