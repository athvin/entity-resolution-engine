#!/usr/bin/env bash
# Phase 3 of the cutover: scale the colour that was live down to zero.
#
# Deliberately NOT --atomic-coupled to the cutover. It runs only after the
# cutover has been verified, so a failure here leaves traffic correctly on the
# new colour with one surplus pod — the harmless direction.
#
# SCALED TO ZERO RATHER THAN DELETED: two serving pods is double the
# steady-state cost of a namespace, and keeping the Deployment means the next
# deploy scales it up with its image already cached. A rollback after this
# point needs the replica count back as well as the selector, which is why
# scripts/ci/deploy-summary.sh prints that command while the pod is still
# there.
#
# Inputs (env): CI_NAMESPACE, LIVE (the colour being retired).
# Run: bash scripts/ci/deploy-retire-colour.sh
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${LIVE:?LIVE must name the colour being retired}"

# Count established sockets on the external listeners. The BFF retains an idle
# loopback connection to er-server:8000 indefinitely, while every response that
# API connection carries has a corresponding external listener to observe.
connection_count() {
	local pod="$1"
	kubectl -n "$CI_NAMESPACE" exec "$pod" -c er-web -- node -e '
const fs = require("fs");
let count = 0;
for (const file of ["/proc/net/tcp", "/proc/net/tcp6"]) {
  let text;
  try { text = fs.readFileSync(file, "utf8"); } catch { continue; }
  for (const line of text.split("\n").slice(1)) {
    const fields = line.trim().split(/\s+/);
    if (fields.length < 4 || fields[3] !== "01") continue;
    const port = Number.parseInt(fields[1].split(":").pop(), 16);
    if ([3000, 8001, 8002].includes(port)) count += 1;
  }
}
process.stdout.write(String(count));
'
}

deadline=$((SECONDS + ${RETIRE_DRAIN_SECONDS:-3600}))
while :; do
	pods="$(kubectl -n "$CI_NAMESPACE" get pods \
		-l "app.kubernetes.io/name=web-api,app.kubernetes.io/instance=er-platform,er.dupezero.com/color=$LIVE" \
		-o jsonpath='{range .items[?(@.status.phase=="Running")]}{.metadata.name}{"\n"}{end}')"
	[ -n "$pods" ] || break
	total=0
	for pod in $pods; do
		count="$(connection_count "$pod")" || {
			echo "::error::could not observe $pod's connections; leaving $LIVE running"
			exit 1
		}
		case "$count" in
		*[!0-9]*)
			echo "::error::invalid connection count '$count' from $pod; leaving $LIVE running"
			exit 1
			;;
		esac
		total=$((total + count))
	done
	if [ "$total" -eq 0 ]; then
		break
	fi
	if [ "$SECONDS" -ge "$deadline" ]; then
		echo "::error::$LIVE still has $total established connections after ${RETIRE_DRAIN_SECONDS:-3600}s; leaving it running"
		exit 1
	fi
	printf '%s still has %s established connections; waiting\n' "$LIVE" "$total"
	sleep "${RETIRE_DRAIN_INTERVAL:-10}"
done

kubectl -n "$CI_NAMESPACE" scale "deploy/web-api-$LIVE" --replicas=0
echo "retired $LIVE"
