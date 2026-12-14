#!/usr/bin/env bash
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${TARGET:?TARGET must name the candidate colour}"
: "${EXPECTED_IMAGE:?EXPECTED_IMAGE must name the candidate API digest}"

deployment_file=$(mktemp)
pods_file=$(mktemp)
trap 'rm -f "$deployment_file" "$pods_file"' EXIT
kubectl -n "$CI_NAMESPACE" get "deploy/web-api-$TARGET" -o json >"$deployment_file"
kubectl -n "$CI_NAMESPACE" get pods -o json >"$pods_file"

DEPLOYMENT_FILE="$deployment_file" PODS_FILE="$pods_file" EXPECTED_IMAGE="$EXPECTED_IMAGE" TARGET="$TARGET" python3 - <<'PY'
import json
import os
import sys

expected = os.environ["EXPECTED_IMAGE"]
target = os.environ["TARGET"]
with open(os.environ["DEPLOYMENT_FILE"]) as stream:
    deployment = json.load(stream)
with open(os.environ["PODS_FILE"]) as stream:
    pods = json.load(stream).get("items", [])

def server_image(spec):
    containers = spec.get("containers", [])
    container = next((item for item in containers if item.get("name") == "er-server"), {})
    return container.get("image", "")

deployment_image = server_image(deployment.get("spec", {}).get("template", {}).get("spec", {}))
if expected not in deployment_image:
    print(f"::error::candidate Deployment declares {deployment_image}; expected {expected}", file=sys.stderr)
    sys.exit(1)
print(f"verified candidate Deployment at {expected}")

selected = []
for pod in pods:
    if pod.get("metadata", {}).get("deletionTimestamp"):
        continue
    labels = pod.get("metadata", {}).get("labels", {})
    if labels.get("app.kubernetes.io/name") == "web-api" and labels.get("er.dupezero.com/color") == target:
        selected.append(pod)
if not selected:
    print("::error::no candidate web pods were observable", file=sys.stderr)
    sys.exit(1)
for pod in selected:
    name = pod.get("metadata", {}).get("name", "<unnamed>")
    if pod.get("metadata", {}).get("deletionTimestamp") or pod.get("status", {}).get("phase") != "Running":
        print(f"::error::candidate web pod {name} is not a stable running pod", file=sys.stderr)
        sys.exit(1)
    statuses = pod.get("status", {}).get("containerStatuses", [])
    status = next((item for item in statuses if item.get("name") == "er-server"), None)
    if not status or not status.get("ready"):
        print(f"::error::candidate web pod {name} is not ready", file=sys.stderr)
        sys.exit(1)
    declared = server_image(pod.get("spec", {}))
    runtime = status.get("imageID", "")
    # A Buildx OCI index can resolve to an application manifest already pulled
    # through an earlier index. Containerd may retain that earlier repo digest.
    if expected not in declared or not runtime:
        print(f"::error::candidate web pod {name} declares {declared}, runs {runtime}; expected declared digest {expected}", file=sys.stderr)
        sys.exit(1)
    print(f"verified candidate web pod {name} declares {expected}, resolved to {runtime}")
PY
