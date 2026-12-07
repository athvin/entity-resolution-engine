# Shared dev-stack environment. Sourced by up.sh, run.sh and seed.mjs's caller;
# the BFF reads the same values (everything here is a fixed dev-only credential,
# never production). REPO_ROOT must be exported by the sourcing script.

STATE_DIR="${REPO_ROOT}/frontend/dev/.state"

# The host port the control-plane Postgres binds. Overridable because 5433 is
# also what the engine's lake-E2E instructions use, so a machine already
# running one of those cannot boot this stack at all — `up.sh` dies on "port is
# already allocated". Export the same value when invoking the tier
# (`ER_DEV_PG_PORT=5470 make frontend-dev` / `frontend-seed` / `frontend-e2e`)
# and everything downstream follows, including the Playwright config, which
# reads ERWEB_DATABASE_URL from the environment before falling back.
export ER_DEV_PG_PORT="${ER_DEV_PG_PORT:-5433}"

# --- er-server (the Rust control plane) -------------------------------------
#
# These three are the WHOLE env contract: `state_from_env` reads
# ER_OPERATOR_TOKEN and ER_PG_DSN, and main.rs reads ER_SERVER_ADDR plus the
# in-process flag. Everything the Python server used to take from the
# environment — config root, drop root, lake templates, tenant DSN template —
# is now per-org data supplied in the `POST /v1/orgs` body instead, so it lives
# in seed.mjs rather than here.
export ER_PG_DSN="postgresql://postgres:er@localhost:${ER_DEV_PG_PORT}/postgres"
export ER_OPERATOR_TOKEN="dev-operator-token"
# 127.0.0.1, not 0.0.0.0: a dev stack has no reason to be reachable off-box.
# The port must stay 8000 because ERSERVER_BASE_URL and the e2e Playwright
# config both hardcode it; the binary's own default is 8080.
export ER_SERVER_ADDR="127.0.0.1:8000"
# The dispatcher runs as its own process (`up.sh` starts `er-dispatcher`),
# which is the topology the chart ships and now the only one there is: the
# in-process arm and the `ER_DISPATCH_IN_PROCESS` flag that selected it are
# both gone (#645). up.sh checks the dispatcher is alive, because two processes
# make the half-up state reachable again.
# No SES in a dev stack; `log` prints what would have been sent, which is what
# keeps invite/reset flows honest without a verified identity.
export ER_MAIL_BACKEND="log"
export ER_MAIL_FROM="dev@er.local"

# --- the tenant workspace ---------------------------------------------------
#
# Local DuckLake: a catalog file plus a data directory, which is exactly what
# every `lake_e2e` case does. Deliberately not MinIO and not a Postgres
# catalog — see the header of compose.yaml for why that is the right trade for
# this tier.
export DEV_ORG="acme-dev"
export LAKE_DIR="${STATE_DIR}/lake"
export CONFIG_DIR="${STATE_DIR}/configs"
export DROP_DIR="${STATE_DIR}/drop"

# --- tenant auto-provisioning (D8) -----------------------------------------
#
# What `POST /v1/orgs` with only a name does — the call the admin
# tenant-create UI makes. Unset, the server answers 503 and
# `see-your-data.spec.ts`'s provisioning journey cannot pass, so the dev stack
# declares a profile.
#
# `local` because this stack's lake is a catalog file plus a data directory;
# the `postgres` mode (a per-tenant `er_t_<org>` catalog database plus an S3
# prefix) is what an AWS environment sets.
#
# One starter config per entity type (#1721): a founder who chooses accounts
# at /welcome, or an admin creating an account dataset, gets the account
# starter. The person starter is the committed test fixture, the config the
# seeded tenant already runs; the account one is the fixture coherent with
# the account model. `ER_PROVISION_CONFIG_TEMPLATE` (no suffix) is still read
# as the person starter when `_PERSON` is unset.
export ER_PROVISION_MODE="local"
export ER_PROVISION_ROOT="${STATE_DIR}/tenants"
export ER_PROVISION_CONFIG_TEMPLATE_PERSON="${REPO_ROOT}/rust/crates/er-cli/tests/fixtures/test.yaml"
export ER_PROVISION_CONFIG_TEMPLATE_ACCOUNT="${REPO_ROOT}/fixtures/static/acct_10/config.yaml"
export ER_PROVISION_ENV_JSON="{\"ER_DUCKDB_THREADS\":\"2\",\"ER_MODEL_PATH\":\"${STATE_DIR}/engine/model_test_v1.json\",\"ER_TF_PATH\":\"${STATE_DIR}/engine/model_test_v1.tf.csv\",\"ER_LEXICON_PATH\":\"${STATE_DIR}/engine/nickname_variants.csv\",\"ER_MODEL_VERSION\":\"v0001\",\"ER_TF_SNAPSHOT_ID\":\"01JWMDTFSNAP00000000000001\"}"
# The shared env's engine settings (model, TF, lexicon) are the PERSON
# engine's, and an account workspace never inherits them (#1731): these are
# its own, the committed account model and its term frequencies. Without this
# variable an account workspace with no trained model refuses its first run
# and names the missing key, rather than scoring companies with the person
# model.
export ER_PROVISION_ENV_JSON_ACCOUNT="{\"ER_MODEL_PATH\":\"${REPO_ROOT}/fixtures/static/acct_model_v1.json\",\"ER_TF_PATH\":\"${REPO_ROOT}/fixtures/static/acct_model_v1.tf.csv\",\"ER_MODEL_VERSION\":\"acct_v1\",\"ER_TF_SNAPSHOT_ID\":\"ACCTTFSNAP0000000000000001\"}"

# --- BFF (Next.js server side) ---------------------------------------------
#
# ERSERVER_OPERATOR_TOKEN must equal ER_OPERATOR_TOKEN above: the BFF relays
# operator-only calls (tenant admin, /v1/email) with it.
export ERSERVER_BASE_URL="http://localhost:8000"
export ERSERVER_OPERATOR_TOKEN="${ER_OPERATOR_TOKEN}"
export ERWEB_DATABASE_URL="postgresql://postgres:er@localhost:${ER_DEV_PG_PORT}/postgres"
export ERWEB_SESSION_SECRET="dev-session-secret-dev-session-secret"
export ERWEB_CREDENTIAL_KEY="3q2+7wEirykuXBXRO26AY9nbZAqAnDzws76jd2GxwkE="
export ERWEB_INSECURE_COOKIES="1" # plain-HTTP localhost
