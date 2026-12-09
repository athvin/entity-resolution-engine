#!/usr/bin/env bash
# The frontend full-stack tier on kind (#1761): the er-platform chart in a
# local kind cluster, so jobs really run, with the BFF and Playwright on the
# host against it.
#
#   scripts/frontend-dev/fullstack-kind.sh          # the tier: up, seed, build, specs
#   scripts/frontend-dev/fullstack-kind.sh up       # cluster + image + chart + erweb schema
#   scripts/frontend-dev/fullstack-kind.sh seed     # frontend/dev/seed.mjs against it
#   scripts/frontend-dev/fullstack-kind.sh e2e [playwright args]   # build the app, run the specs
#   scripts/frontend-dev/fullstack-kind.sh down     # delete the cluster, registry, image, data
#
# `make frontend-e2e` is the first form and `make frontend-e2e-down` the last.
#
# WHY KIND. Since #645 a dispatcher claims nothing without an executor, and the
# executor's only route to a pod is an in-cluster Kubernetes identity; #638
# decided that anything needing real job execution points at kind, and §13 of
# the batch-orchestration design refuses a local executor. The host dev stack
# (`make frontend-dev`) therefore runs no job at all, so its seed could never
# settle and every spec that logs in was blocked behind it.
#
# WHAT IS REUSED, NOT REWRITTEN. scripts/kind_env.sh stands the chart up exactly
# as the kind probe does (registry, cluster, content-addressed image, Postgres,
# values-kind.yaml), parameterised so this cluster gets its own name, registry
# and port. On top: values-kind-fullstack.yaml (a provisioning profile, er-api on
# a node port), cluster-fullstack.yaml (the node ports mapped to loopback on the
# host) and postgres-hostport.yaml (er-postgres on a node port, for the BFF).
#
# NEVER another cluster. The default name is er-fullstack, and `er-kind` (the
# probe's) is refused, so `down` cannot delete a cluster this tier did not make.
#
# Knobs (all optional): ER_FULLSTACK_CLUSTER (er-fullstack),
# ER_FULLSTACK_REGISTRY_PORT (5002), ER_FULLSTACK_API_PORT (18080),
# ER_FULLSTACK_PG_PORT (15433), ER_FULLSTACK_DATA_DIR (/tmp/er-fullstack/srv),
# ER_FULLSTACK_SKIP_BUILD=1 (reuse .next), ER_KIND_SKIP_BUILD=1 (reuse the image),
# ER_FULLSTACK_REUSE_WEB=1 (let Playwright adopt servers already on :3200/:8030).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

CLUSTER="${ER_FULLSTACK_CLUSTER:-er-fullstack}"
NS=er-kind
CTX="kind-${CLUSTER}"
REG_PORT="${ER_FULLSTACK_REGISTRY_PORT:-5002}"
API_PORT="${ER_FULLSTACK_API_PORT:-18080}"
PG_PORT="${ER_FULLSTACK_PG_PORT:-15433}"
DATA_DIR="${ER_FULLSTACK_DATA_DIR:-/tmp/er-fullstack/srv}"
# Where the chart mounts the shared volume in every pod (`efs.mountPath`).
SERVER_ROOT=/srv/er
# playwright.e2e.config.ts serves the built app here, and the mock Google IdP
# the founder's sign-in uses (#1619) beside it.
WEB_PORT=3200
IDP_PORT=8030
SEEDED="${DATA_DIR}/.seeded"

log() { echo "fullstack-kind: $*" >&2; }
die() { echo "fullstack-kind: $*" >&2; exit 1; }

[ "${CLUSTER}" != "er-kind" ] ||
    die "er-kind is the kind probe's cluster (scripts/kind_env.sh); pick another ER_FULLSTACK_CLUSTER"
# `up` and `down` delete this directory, so it must be one of this tier's own.
case "${DATA_DIR}" in
    /*/*/*) ;;
    *) die "ER_FULLSTACK_DATA_DIR must be an absolute path at least three levels deep (got '${DATA_DIR}')" ;;
esac

for tool in kind kubectl helm docker node corepack curl; do
    command -v "${tool}" >/dev/null 2>&1 || die "${tool} is not on PATH"
done

# True when something on this machine accepts connections on the port.
port_held() { (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; }

cluster_exists() { kind get clusters 2>/dev/null | grep -x "${CLUSTER}" >/dev/null; }

kind_env() {
    ER_KIND_CLUSTER="${CLUSTER}" \
        ER_KIND_REGISTRY_PORT="${REG_PORT}" \
        ER_KIND_DATA_DIR="${DATA_DIR}" \
        ER_KIND_CLUSTER_CONFIG="${CLUSTER_CONFIG:-}" \
        ER_KIND_VALUES="${REPO_ROOT}/infra/k8s/charts/er-platform/values-kind-fullstack.yaml" \
        bash "${REPO_ROOT}/scripts/kind_env.sh" "$@"
}

# The environment every host-side client shares: the seed, the erweb
# migrations and the BFF. env.sh supplies the dev-only BFF constants (session
# secret, credential key) so they have one definition; everything that names
# the stack is then pointed at the cluster. The operator token is minted per
# cluster by kind_env.sh and read back here into the environment only — it is
# never printed or written to a file.
stack_env() {
    # shellcheck source=scripts/frontend-dev/env.sh
    source "${SCRIPT_DIR}/env.sh"
    cluster_exists || die "no ${CLUSTER} cluster — run: $0 up"
    local token
    token="$(kubectl --context "${CTX}" -n "${NS}" --request-timeout=60s get secret er-erserver-env \
        -o jsonpath='{.data.ERSERVER_OPERATOR_TOKEN}' | base64 -d)"
    [ -n "${token}" ] || die "er-erserver-env carries no operator token"
    export ER_OPERATOR_TOKEN="${token}"
    export ERSERVER_OPERATOR_TOKEN="${token}"
    export ERSERVER_BASE_URL="http://localhost:${API_PORT}"
    export ERWEB_DATABASE_URL="postgresql://er:er@localhost:${PG_PORT}/er"
}

# Both sides of the browser redirect use the same signing keys and one-time codes.
configure_oidc_fixture() (
    source "${SCRIPT_DIR}/env.sh"
    local k=(kubectl --context "${CTX}" --namespace "${NS}")
    local node_image fixture_revision
    node_image="$(awk '$1 == "FROM" && $NF == "runtime" {print $2}' "${REPO_ROOT}/frontend/Dockerfile")"
    [[ "${node_image}" == node:*@sha256:* ]] || die "missing pinned frontend Node image"
    "${k[@]}" create configmap fullstack-oidc \
        --from-file="${REPO_ROOT}/frontend/tests/e2e/mock-idp.mjs" \
        --from-file="${REPO_ROOT}/frontend/tests/mock-erserver/oidc.mjs" \
        --dry-run=client -o yaml | "${k[@]}" apply -f - >/dev/null
    # The Helm release owns the references on er-server. Supply just these
    # secret keys so a repeat install can keep the same pod environment.
    printf '%s' "${ERWEB_SESSION_SECRET}" | "${k[@]}" create secret generic er-erweb-env \
        --from-file=ERWEB_SESSION_SECRET=/dev/stdin \
        --from-literal=ERWEB_GOOGLE_SSO_ENABLED=1 \
        --from-literal=ERWEB_SELF_SERVE_SIGNUP_ENABLED=1 \
        --from-literal=ERWEB_OIDC_GOOGLE_CLIENT_ID=mock-google-client \
        --from-literal=ERWEB_OIDC_GOOGLE_CLIENT_SECRET=mock-google-secret \
        --from-literal=ERWEB_OIDC_GOOGLE_ISSUER=http://localhost:8030/oidc \
        --dry-run=client -o yaml | "${k[@]}" apply --server-side --field-manager=er-fullstack-oidc -f - >/dev/null
    # A process reads its secret environment and the mock issuer at startup.
    # Roll the fixture when either object changes, including an existing cluster.
    fixture_revision=$("${k[@]}" get configmap/fullstack-oidc secret/er-erweb-env \
        -o jsonpath='{range .items[*]}{.metadata.resourceVersion}{"."}{end}')
    sed -e "s|__NODE_IMAGE__|${node_image}|" -e "s|__FIXTURE_REVISION__|${fixture_revision}|" \
        "${REPO_ROOT}/infra/k8s/kind/fullstack-oidc-patch.yaml" |
        "${k[@]}" patch deployment web-api-blue --type=strategic --patch-file=/dev/stdin >/dev/null
    "${k[@]}" rollout status deployment/web-api-blue --timeout=5m
)

up() {
    local fresh=0
    if ! cluster_exists; then
        fresh=1
        for port in "${API_PORT}" "${PG_PORT}"; do
            ! port_held "${port}" ||
                die "port ${port} is already held; set ER_FULLSTACK_API_PORT / ER_FULLSTACK_PG_PORT"
        done
        # A new cluster is a new, empty Postgres (emptyDir), so lakes left by a
        # previous cluster would describe orgs this database has never heard
        # of. Start the shared volume clean with it.
        rm -rf "${DATA_DIR}"
    fi

    # The provisioning profile's files (values-kind-fullstack.yaml), staged
    # before the chart installs. engine/ is ER_PROVISION_ENGINE_SEED_DIR:
    # provisioning copies all of it into each org's own
    # tenants/<org>/_engine/, where that org's `train` appends its TF snapshot
    # (#1827), so nothing a tenant does writes to these files.
    local prov="${DATA_DIR}/provision"
    mkdir -p "${prov}/starters" "${prov}/engine" "${DATA_DIR}/tenants"
    cp "${REPO_ROOT}/rust/crates/er-cli/tests/fixtures/test.yaml" "${prov}/starters/person.yaml"
    cp "${REPO_ROOT}/fixtures/static/acct_10/config.yaml" "${prov}/starters/account.yaml"
    for f in model_test_v1.json model_test_v1.tf.csv acct_model_v1.json acct_model_v1.tf.csv; do
        cp "${REPO_ROOT}/fixtures/static/${f}" "${prov}/engine/${f}"
    done
    cp "${REPO_ROOT}/rust/crates/er-cli/tests/fixtures/nickname_variants.csv" "${prov}/engine/"

    # The cluster config with this run's host ports; kind_env.sh substitutes
    # the data directory and names the cluster.
    CLUSTER_CONFIG="$(mktemp "${TMPDIR:-/tmp}/er-fullstack-cluster.XXXXXX")"
    sed -e "s|__ER_FULLSTACK_API_PORT__|${API_PORT}|" \
        -e "s|__ER_FULLSTACK_PG_PORT__|${PG_PORT}|" \
        "${REPO_ROOT}/infra/k8s/kind/cluster-fullstack.yaml" >"${CLUSTER_CONFIG}"
    kind_env up
    configure_oidc_fixture
    rm -f "${CLUSTER_CONFIG}"

    kubectl --context "${CTX}" --request-timeout=60s apply -f "${REPO_ROOT}/infra/k8s/kind/postgres-hostport.yaml" >/dev/null

    # `/readyz`, not `/healthz`: healthz is a static literal that answers while
    # Postgres is unreachable (see check_kind.sh).
    log "waiting for er-api on http://localhost:${API_PORT}/readyz"
    for _ in $(seq 1 120); do
        curl -fsS "http://localhost:${API_PORT}/readyz" >/dev/null 2>&1 && break
        sleep 1
    done
    curl -fsS "http://localhost:${API_PORT}/readyz" >/dev/null ||
        die "er-api never became ready on :${API_PORT}"
    for _ in $(seq 1 60); do
        port_held "${PG_PORT}" && break
        sleep 1
    done
    port_held "${PG_PORT}" || die "er-postgres never answered on :${PG_PORT}"

    # The BFF's own schema, in the same database as the control plane's — the
    # chart's er-db-migrate hook would do this, but it is guarded by
    # `web.enabled`, off on kind.
    (cd "${REPO_ROOT}/frontend" && corepack pnpm install --frozen-lockfile >/dev/null)
    (
        stack_env
        cd "${REPO_ROOT}/frontend"
        corepack pnpm db:migrate
    )
    [ "${fresh}" = 0 ] || log "fresh cluster: the seed runs next"
    log "up: er-api http://localhost:${API_PORT} · postgres localhost:${PG_PORT} · data ${DATA_DIR}"
}

# The seeded tenant's lake catalog: a database on the cluster's Postgres, not a
# DuckDB file (#1742). On a file catalog a `/v1` lake read and a pipeline run
# lock each other out, and the run fails terminally with `open lake: database
# error` — which is exactly what the tier does all day: its specs publish,
# unmerge and deliver while the page they are on keeps reading. Postgres is how
# a deployed lake's catalog is meant to work anyway; the data stays on the
# shared volume. Provisioned tenants get the same through the profile, which is
# in Postgres mode since #1796; the seed's tenant is registered directly (BYO),
# so it names its catalog here.
SEED_DB=er_t_acme_dev
SEED_CATALOG="postgres:host=er-postgres port=5432 user=er password=er dbname=${SEED_DB}"

seed_database() {
    local pg have
    pg="$(kubectl --context "${CTX}" -n "${NS}" --request-timeout=60s get pods \
        -l app.kubernetes.io/name=er-postgres -o jsonpath='{.items[0].metadata.name}')"
    have="$(kubectl --context "${CTX}" -n "${NS}" --request-timeout=60s exec "${pg}" -- \
        psql -U er -d er -tAc "SELECT 1 FROM pg_database WHERE datname = '${SEED_DB}'")"
    if [ "${have}" != "1" ]; then
        kubectl --context "${CTX}" -n "${NS}" --request-timeout=60s exec "${pg}" -- \
            psql -U er -d er -c "CREATE DATABASE ${SEED_DB}" >/dev/null
        log "created the seeded tenant's catalog database ${SEED_DB}"
    fi
}

seed() {
    seed_database
    (
        stack_env
        export ER_SEED_LAKE_CATALOG="${SEED_CATALOG}"
        export DEV_ORG=acme-dev
        export CONFIG_DIR="${DATA_DIR}/configs"
        export DROP_DIR="${DATA_DIR}/drop/${DEV_ORG}"
        export LAKE_DIR="${DATA_DIR}/data/${DEV_ORG}"
        export ENGINE_DIR="${DATA_DIR}/engine/${DEV_ORG}"
        export ER_SEED_SERVER_PATHS="${DATA_DIR}=${SERVER_ROOT}"
        node "${REPO_ROOT}/frontend/dev/seed.mjs"
    )
    touch "${SEEDED}"
}

e2e() {
    for port in "${WEB_PORT}" "${IDP_PORT}"; do
        if [ -z "${ER_FULLSTACK_REUSE_WEB:-}" ] && port_held "${port}"; then
            # Playwright's `reuseExistingServer` would adopt it and test whatever
            # that process serves — another session's, quite possibly.
            die "port ${port} is already held; stop that server (or set ER_FULLSTACK_REUSE_WEB=1 if it is this checkout's)"
        fi
    done
    (cd "${REPO_ROOT}/frontend" && corepack pnpm install --frozen-lockfile >/dev/null)
    if [ -z "${ER_FULLSTACK_SKIP_BUILD:-}" ]; then
        # `next start` serves whatever is in .next, so an unbuilt change would
        # be tested as the previous build.
        log "building the app (ER_FULLSTACK_SKIP_BUILD=1 reuses .next)"
        (cd "${REPO_ROOT}/frontend" && corepack pnpm build)
    fi
    (
        stack_env
        export ER_FULLSTACK_IDP_CONTEXT="${CTX}" ER_FULLSTACK_IDP_NAMESPACE="${NS}"
        export FRONTEND_E2E=1
        cd "${REPO_ROOT}/frontend"
        corepack pnpm test:e2e:full "$@"
    )
}

down() {
    cluster_exists || log "no ${CLUSTER} cluster"
    kind_env down
    # The images this tier built and pushed, by the registry port it owns.
    local images
    images="$(docker images --format '{{.Repository}}:{{.Tag}}' "localhost:${REG_PORT}/er-api" || true)"
    if [ -n "${images}" ]; then
        # shellcheck disable=SC2086 # one image reference per word
        docker rmi ${images} >/dev/null || true
    fi
    rm -rf "${DATA_DIR}"
    log "down: ${CLUSTER}, its registry, its images and ${DATA_DIR} removed"
}

case "${1:-all}" in
    up) up ;;
    seed) seed ;;
    e2e) shift; e2e "$@" ;;
    down) down ;;
    all)
        up
        if [ -f "${SEEDED}" ]; then
            log "already seeded (${SEEDED}); '$0 down' starts clean"
        else
            seed
        fi
        e2e
        ;;
    *) echo "usage: $0 [all|up|seed|e2e [playwright args]|down]" >&2; exit 2 ;;
esac
