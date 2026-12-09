#!/usr/bin/env bash
# The kind probe environment (batch-orchestration-design §11 Phase 2):
#
#   scripts/kind_env.sh up      # registry + cluster + image + postgres + chart
#   scripts/kind_env.sh down    # delete the cluster and the registry
#
# `up` is idempotent: an existing registry/cluster is reused, the image is
# rebuilt only when ER_KIND_SKIP_BUILD is unset, and the helm release upgrades
# in place. The data directory (ER_KIND_DATA_DIR, default /tmp/er-kind/srv) is
# the host side of the node's /mnt/er extraMount — the chart's hostPath PV, so
# the probe can write tenant configs onto the "shared filesystem" directly.
#
# The registry wiring is kind's documented local-registry pattern: a registry
# container on the kind docker network, containerd pointed at it through a
# hosts.d entry on every node, and the LocalRegistryHosting ConfigMap for
# tooling that reads it.
#
# A SECOND cluster reuses this script rather than a copy of it (#1761): the
# frontend full-stack tier (scripts/frontend-dev/fullstack-kind.sh) stands the
# same chart up beside the probe's. Unset, every knob below is the probe's own
# value, so `make kind-up` and kind.yml behave exactly as before.
#
#   ER_KIND_CLUSTER         the cluster name (default er-kind); the registry is
#                           <cluster>-registry, so `down` never deletes another
#                           cluster's registry
#   ER_KIND_REGISTRY_PORT   the registry's host port (default 5001)
#   ER_KIND_CLUSTER_CONFIG  the kind config (default infra/k8s/kind/cluster.yaml);
#                           `__ER_KIND_DATA_DIR__` in it is substituted
#   ER_KIND_VALUES          extra chart values files, colon-separated, layered
#                           after values-kind.yaml
#   ER_KIND_WEB_SCHEMA      1 enables the web schema hook on the local database
set -euo pipefail

CLUSTER="${ER_KIND_CLUSTER:-er-kind}"
NS=er-kind
REG_NAME="${CLUSTER}-registry"
REG_PORT="${ER_KIND_REGISTRY_PORT:-5001}"
# Content-addressed, never a mutable tag (#815): a tag the node already holds
# is not pulled again (the chart sets no imagePullPolicy, so it is
# IfNotPresent), and `:kind` silently kept a five-day-old image while the probe
# reported on it. The short HEAD, plus a hash of the diff when the tree is dirty.
image_tag() {
    local head dirty
    head="$(git -C "$(dirname "${BASH_SOURCE[0]}")/.." rev-parse --short=12 HEAD)"
    dirty="$(git -C "$(dirname "${BASH_SOURCE[0]}")/.." diff HEAD | shasum | cut -c1-8)"
    if git -C "$(dirname "${BASH_SOURCE[0]}")/.." diff --quiet HEAD; then
        echo "${head}"
    else
        echo "${head}-dirty-${dirty}"
    fi
}
IMAGE_TAG="${ER_KIND_IMAGE_TAG:-$(image_tag)}"
DATA_DIR="${ER_KIND_DATA_DIR:-/tmp/er-kind/srv}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CTX="kind-${CLUSTER}"
CLUSTER_CONFIG="${ER_KIND_CLUSTER_CONFIG:-${ROOT}/infra/k8s/kind/cluster.yaml}"
EXTRA_VALUES=()
IFS=':' read -r -a _values <<<"${ER_KIND_VALUES:-}"
for _v in ${_values[@]+"${_values[@]}"}; do
    [ -n "${_v}" ] && EXTRA_VALUES+=(-f "${_v}")
done

log() { echo "kind_env: $*" >&2; }

down() {
    kind delete cluster --name "${CLUSTER}" 2>/dev/null || true
    docker rm -f "${REG_NAME}" 2>/dev/null || true
    log "down: cluster and registry removed (data dir ${DATA_DIR} left in place)"
}

up() {
    # 1. The local registry, on the host's loopback only.
    if [ "$(docker inspect -f '{{.State.Running}}' "${REG_NAME}" 2>/dev/null || true)" != 'true' ]; then
        docker run -d --restart=always -p "127.0.0.1:${REG_PORT}:5000" \
            --network bridge --name "${REG_NAME}" registry:3 >/dev/null
        log "registry ${REG_NAME} started on localhost:${REG_PORT}"
    fi

    # 2. The cluster, with the data mount substituted in.
    mkdir -p "${DATA_DIR}/configs" "${DATA_DIR}/drop" "${DATA_DIR}/data"
    # The pods run as uid 1001 (the image's er user) and hostPath preserves
    # host ownership, so the tree must be writable for them.
    chmod -R a+rwx "${DATA_DIR}"
    if ! kind get clusters 2>/dev/null | grep -x "${CLUSTER}" >/dev/null; then
        # `--name` overrides the config's own `name:`, so one config file can
        # never stand up a cluster under a name this script does not manage.
        sed "s|__ER_KIND_DATA_DIR__|${DATA_DIR}|" "${CLUSTER_CONFIG}" \
            | kind create cluster --name "${CLUSTER}" --config=-
    fi

    # 3. containerd → registry, on every node (the documented hosts.d pattern).
    REGISTRY_DIR="/etc/containerd/certs.d/localhost:${REG_PORT}"
    for node in $(kind get nodes --name "${CLUSTER}"); do
        docker exec "${node}" mkdir -p "${REGISTRY_DIR}"
        cat <<EOF | docker exec -i "${node}" cp /dev/stdin "${REGISTRY_DIR}/hosts.toml"
[host."http://${REG_NAME}:5000"]
EOF
    done
    if [ "$(docker inspect -f='{{json .NetworkSettings.Networks.kind}}' "${REG_NAME}")" = 'null' ]; then
        docker network connect kind "${REG_NAME}"
    fi
    kubectl --context "${CTX}" apply -f - <<EOF
apiVersion: v1
kind: ConfigMap
metadata:
  name: local-registry-hosting
  namespace: kube-public
data:
  localRegistryHosting.v1: |
    host: "localhost:${REG_PORT}"
    help: "https://kind.sigs.k8s.io/docs/user/local-registry/"
EOF

    # 4. The image: the one multicall er-api build, host-native arch (the kind
    # node runs whatever the host's docker runs).
    if [ -z "${ER_KIND_SKIP_BUILD:-}" ]; then
        log "building localhost:${REG_PORT}/er-api:${IMAGE_TAG} (set ER_KIND_SKIP_BUILD=1 to reuse)"
        docker build -t "localhost:${REG_PORT}/er-api:${IMAGE_TAG}" -f "${ROOT}/rust/Dockerfile" "${ROOT}/rust"
    fi
    docker push "localhost:${REG_PORT}/er-api:${IMAGE_TAG}" >/dev/null
    log "image pushed"

    # 5. Cluster-scoped objects + the namespace's substrate.
    kubectl --context "${CTX}" apply -f "${ROOT}/infra/k8s/priorityclasses/"
    kubectl --context "${CTX}" create namespace "${NS}" --dry-run=client -o yaml \
        | kubectl --context "${CTX}" apply -f -
    kubectl --context "${CTX}" apply -f "${ROOT}/infra/k8s/kind/postgres.yaml"

    # 6. The secret the chart's ExternalSecrets would have projected. The
    # operator token is minted per cluster and read back on re-up.
    if ! kubectl --context "${CTX}" -n "${NS}" get secret er-erserver-env >/dev/null 2>&1; then
        kubectl --context "${CTX}" -n "${NS}" create secret generic er-erserver-env \
            --from-literal=ERSERVER_DSN="host=er-postgres port=5432 user=er password=er dbname=er" \
            --from-literal=ERSERVER_OPERATOR_TOKEN="$(head -c32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
    fi
    if [ "${ER_KIND_WEB_SCHEMA:-}" = 1 ]; then
        kubectl --context "${CTX}" -n "${NS}" create secret generic er-erweb-env \
            --from-literal=ERWEB_DATABASE_URL="postgresql://er:er@er-postgres:5432/er" \
            --dry-run=client -o yaml |
            kubectl --context "${CTX}" -n "${NS}" apply --server-side \
                --field-manager=er-kind-web-schema -f - >/dev/null
        EXTRA_VALUES+=(--set webSchema.enabled=true)
    fi

    kubectl --context "${CTX}" -n "${NS}" rollout status deploy/er-postgres --timeout=120s

    # 7. The release, under the kind profile.
    helm --kube-context "${CTX}" upgrade --install er-platform \
        "${ROOT}/infra/k8s/charts/er-platform" \
        --namespace "${NS}" \
        -f "${ROOT}/infra/k8s/charts/er-platform/values-kind.yaml" \
        ${EXTRA_VALUES[@]+"${EXTRA_VALUES[@]}"} \
        --set "images.registry=localhost:${REG_PORT}" \
        --set "images.tag=${IMAGE_TAG}" \
        --atomic --wait --timeout 5m
    # Check the serving workloads. Completed hook and task pods can retain
    # the preceding release's digest until their Job history expires.
    local want got
    want="$(docker inspect --format '{{index .RepoDigests 0}}' "localhost:${REG_PORT}/er-api:${IMAGE_TAG}" | sed 's/.*@//')"
    got="$(kubectl --context "${CTX}" -n "${NS}" get pods \
        -l 'app.kubernetes.io/component in (web-api,dispatcher)' \
        --field-selector=status.phase=Running \
        -o jsonpath='{range .items[*]}{range .status.containerStatuses[*]}{.imageID}{"\n"}{end}{end}' \
        | sed -n '/er-api/s/.*@//p' | sort -u)"
    if [ "${got}" != "${want}" ]; then
        log "pods run ${got}, not the image just built (${want})"
        exit 1
    fi
    if [ "${ER_KIND_WEB_SCHEMA:-}" = 1 ]; then
        # A release can become ready with its hook absent. Read the real ledger
        # and compare its timestamps and hashes with the original SQL bytes.
        local expected actual
        expected="$(python3 - "${ROOT}/frontend/drizzle" <<'PY'
import hashlib
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
entries = json.loads((root / "meta/_journal.json").read_text())["entries"]
assert entries, "expected a nonempty migration history"
for entry in entries:
    sql = (root / (entry["tag"] + ".sql")).read_bytes()
    print(f"{entry['when']}|{hashlib.sha256(sql).hexdigest()}")
PY
)"
        actual="$(kubectl --context "${CTX}" -n "${NS}" exec deploy/er-postgres -- \
            psql -X -U er -d er -At -v ON_ERROR_STOP=1 -c \
            'SELECT created_at, hash FROM drizzle.__drizzle_migrations ORDER BY created_at, id')"
        if [ "${expected}" != "${actual}" ]; then
            log "the deployed web migration journal differs from Drizzle"
            diff -u <(printf '%s\n' "${expected}") <(printf '%s\n' "${actual}") || true
            exit 1
        fi
        log "the deployed web migration journal matches Drizzle"
    fi
    log "up: er-platform installed in ${NS} from er-api:${IMAGE_TAG} (${want}) (kubectl --context ${CTX} -n ${NS} get pods)"
}

case "${1:-}" in
    up) up ;;
    down) down ;;
    *) echo "usage: $0 up|down" >&2; exit 2 ;;
esac
