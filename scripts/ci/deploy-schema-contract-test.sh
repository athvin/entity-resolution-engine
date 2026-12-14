#!/usr/bin/env bash
set -euo pipefail

ROOT=${ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
EXPECTED='sha256:1111111111111111111111111111111111111111111111111111111111111111'
OLD='sha256:2222222222222222222222222222222222222222222222222222222222222222'
export EXPECTED OLD

cat > "$TMP/kubectl" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$CALL_LOG"
if [[ " $* " == *' get pods '* ]]; then
  cat "$PODS_FILE"
fi
SH
chmod +x "$TMP/kubectl"

for scenario in old_web old_dispatcher missing_dispatcher current current_resolved current_large; do
  python3 - "$scenario" "$TMP/pods.json" <<'PY'
import json
import os
import sys
scenario, path = sys.argv[1:]
expected = os.environ["EXPECTED"]
old = os.environ["OLD"]
digest = old if scenario == "old_web" else expected
web = {
    "metadata": {"name": "web-new", "labels": {"app.kubernetes.io/name": "web-api", "er.dupezero.com/color": "green"}},
    "spec": {"containers": [{"name": "er-server", "image": f"repo@{digest}"}]},
    "status": {"phase": "Running", "containerStatuses": [{"name": "er-server", "ready": True, "imageID": f"containerd://{old if scenario == 'current_resolved' else digest}"}]},
}
dispatcher_digest = old if scenario == "old_dispatcher" else expected
dispatcher = {
    "metadata": {"name": "dispatcher-new", "labels": {"app.kubernetes.io/name": "er-dispatcher"}},
    "spec": {"containers": [{"name": "er-dispatcher", "image": f"repo@{dispatcher_digest}"}]},
    "status": {"phase": "Running", "containerStatuses": [{"name": "er-dispatcher", "ready": True, "imageID": f"containerd://{dispatcher_digest}"}]},
}
items = [web] if scenario == "missing_dispatcher" else [web, dispatcher]
if scenario == "current_large":
    items += [
        {
            "metadata": {
                "name": f"retired-{i}",
                "labels": {"app.kubernetes.io/name": "other"},
                "annotations": {"padding": "x" * 512},
            }
        }
        for i in range(2500)
    ]
payload = json.dumps({"items": items})
if scenario == "current_large" and len(payload) < 1_000_000:
    raise AssertionError("the large-list fixture must exceed the argument-list failure")
with open(path, "w") as f:
    f.write(payload)
PY
  : > "$TMP/calls"
  set +e
  PATH="$TMP:$PATH" PODS_FILE="$TMP/pods.json" CALL_LOG="$TMP/calls" \
    CI_NAMESPACE=app TARGET=green EXPECTED_IMAGE="$EXPECTED" \
    bash "$ROOT/scripts/ci/deploy-schema-contract.sh" > "$TMP/out" 2>&1
  status=$?
  set -e
  if [[ $scenario == current || $scenario == current_resolved || $scenario == current_large ]]; then
    if [[ $status -ne 0 ]] || ! grep 'migrate-contract' "$TMP/calls" >/dev/null; then
      cat "$TMP/out" >&2
      exit 1
    fi
  else
    if [[ $status -eq 0 ]] || grep 'migrate-contract' "$TMP/calls" >/dev/null; then
      cat "$TMP/out" >&2
      printf 'schema contract self-test: %s reached the destructive command\n' "$scenario" >&2
      exit 1
    fi
  fi
done
printf 'schema-contract self-test: old/missing serving builds refuse before exec; current build and >1 MB pod list run\n'
