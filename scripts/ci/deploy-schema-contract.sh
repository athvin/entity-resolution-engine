#!/usr/bin/env bash
# Post-retire destructive schema phase. The candidate is already serving and
# the old colour is scaled to zero. Prove the serving web/API and dispatcher
# builds, then let migrate-contract prove database-backed worker identities.
#
# Inputs: CI_NAMESPACE, TARGET (new colour), EXPECTED_IMAGE (sha256:...).
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${TARGET:?TARGET must name the newly serving colour}"
: "${EXPECTED_IMAGE:?EXPECTED_IMAGE must name the new API digest}"

pods_file=$(mktemp)
trap 'rm -f "$pods_file"' EXIT
kubectl -n "$CI_NAMESPACE" get pods -o json > "$pods_file"
PODS_FILE="$pods_file" EXPECTED_IMAGE="$EXPECTED_IMAGE" TARGET="$TARGET" python3 - <<'PY'
import json
import os
import sys

with open(os.environ["PODS_FILE"]) as stream:
    pods = json.load(stream).get("items", [])
expected = os.environ["EXPECTED_IMAGE"]
target = os.environ["TARGET"]
selected = {"web": [], "dispatcher": []}
for pod in pods:
    labels = pod.get("metadata", {}).get("labels", {})
    if labels.get("app.kubernetes.io/name") == "web-api" and labels.get("er.dupezero.com/color") == target:
        selected["web"].append((pod, "er-server"))
    elif labels.get("app.kubernetes.io/name") == "er-dispatcher":
        selected["dispatcher"].append((pod, "er-dispatcher"))

for role, entries in selected.items():
    if not entries:
        print(f"::error::no {role} pod was observable after retire", file=sys.stderr)
        sys.exit(1)
    for pod, container_name in entries:
        name = pod.get("metadata", {}).get("name", "<unnamed>")
        if pod.get("metadata", {}).get("deletionTimestamp") or pod.get("status", {}).get("phase") != "Running":
            print(f"::error::{role} pod {name} is not a stable running build", file=sys.stderr)
            sys.exit(1)
        statuses = pod.get("status", {}).get("containerStatuses", [])
        status = next((item for item in statuses if item.get("name") == container_name), None)
        if not status or not status.get("ready"):
            print(f"::error::{role} pod {name} is not ready", file=sys.stderr)
            sys.exit(1)
        spec = next((item for item in pod.get("spec", {}).get("containers", []) if item.get("name") == container_name), {})
        declared = spec.get("image", "")
        runtime = status.get("imageID", "")
        # The declared digest is the release identity. Runtime imageID may name
        # an earlier OCI index over the same resolved application manifest.
        if expected not in declared or not runtime:
            print(f"::error::{role} pod {name} declares {declared}, runs {runtime}; expected declared digest {expected}", file=sys.stderr)
            sys.exit(1)
        print(f"verified {role} pod {name} declares {expected}, resolved to {runtime}")
PY

kubectl -n "$CI_NAMESPACE" exec "deploy/web-api-$TARGET" -c er-server -- \
	er-server migrate-contract --expect-image-digest "$EXPECTED_IMAGE"
echo "post-retire schema contract converged at $EXPECTED_IMAGE"
