#!/usr/bin/env bash
# Run the tenant apply only after the Services and dispatcher have selected the
# release. The CronJob supplies the active image and the sweep's normal settings.
set -euo pipefail

job="er-tenant-migrate-${DEPLOY_SHA:0:12}"
kubectl -n "$CI_NAMESPACE" delete job "$job" --ignore-not-found
kubectl -n "$CI_NAMESPACE" create job "$job" --from=cronjob/er-tenant-drift

deadline=$((SECONDS + MIGRATION_HELM_TIMEOUT_MINUTES * 60))
while true; do
	status="$(kubectl -n "$CI_NAMESPACE" get job "$job" -o json)"
	read -r succeeded failed < <(python3 -c \
		'import json, sys; s = json.load(sys.stdin).get("status", {}); print(s.get("succeeded", 0), s.get("failed", 0))' \
		<<<"$status")
	if [ "${succeeded:-0}" -ge 1 ]; then
		kubectl -n "$CI_NAMESPACE" logs "job/$job"
		kubectl -n "$CI_NAMESPACE" delete job "$job"
		exit 0
	fi
	if [ "${failed:-0}" -ge 1 ]; then
		kubectl -n "$CI_NAMESPACE" logs "job/$job"
		echo "::error::tenant migration failed; job/$job remains for inspection"
		exit 1
	fi
	if [ "$SECONDS" -ge "$deadline" ]; then
		kubectl -n "$CI_NAMESPACE" logs "job/$job" || true
		echo "::error::tenant migration did not settle within ${MIGRATION_HELM_TIMEOUT_MINUTES}m; job/$job remains"
		exit 1
	fi
	sleep 5
done
