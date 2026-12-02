#!/usr/bin/env bash
# Say why a deploy's helm hook failed, in the run log (#1385).
#
# `helm upgrade --atomic` reports a failed hook as "timed out waiting for the
# condition" and nothing more, then rolls the release back. The hook's job
# outlives that rollback, because the chart's delete policy is
# `before-hook-creation,hook-succeeded`: it is deleted only when the NEXT deploy
# creates its own. So the step right after the failure is the one moment its
# pods, events and logs can be read, and after it nobody can, cluster access or
# not. On 2026-11-29 the dev deploy's `er-tenant-migrate` hook timed out on
# every merge for two hours and recovered undiagnosed for exactly that reason.
#
# Read-only: get, describe, logs and events. It never fails the job (no `set
# -e`, every probe guarded): the deploy has already failed, and a diagnostics
# step failing in a different way would only bury that.
#
# Inputs (env): CI_NAMESPACE. Needs the kubeconfig an earlier step wrote.
# Run: bash scripts/ci/deploy-hook-diagnostics.sh
set -uo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
ns=$CI_NAMESPACE
# Every helm hook the chart runs: the schema, tenant and web-db migrations.
selector=app.kubernetes.io/component=migrations

group() { echo "::group::$1"; }
endgroup() { echo "::endgroup::"; }

group "hook jobs in ${ns} (${selector})"
kubectl -n "$ns" get jobs -l "$selector" -o wide || true
endgroup

jobs=$(kubectl -n "$ns" get jobs -l "$selector" -o jsonpath='{.items[*].metadata.name}' 2>/dev/null || true)
for job in $jobs; do
	group "job/${job}: describe"
	kubectl -n "$ns" describe "job/${job}" || true
	endgroup
	# The Job controller labels its own pods, whatever the template adds.
	pods=$(kubectl -n "$ns" get pods -l "job-name=${job}" -o jsonpath='{.items[*].metadata.name}' 2>/dev/null || true)
	if [ -z "$pods" ]; then
		echo "job/${job} has no pods: it was never scheduled. The events below say why."
	fi
	for pod in $pods; do
		group "pod/${pod}: describe"
		kubectl -n "$ns" describe "pod/${pod}" || true
		endgroup
		group "pod/${pod}: its last 200 log lines"
		kubectl -n "$ns" logs "pod/${pod}" --all-containers --tail=200 || true
		endgroup
	done
done

group "the namespace's last 60 events"
kubectl -n "$ns" get events --sort-by=.lastTimestamp 2>/dev/null | tail -n 60 || true
endgroup

group "helm history"
helm -n "$ns" history er-platform --max 5 || true
endgroup

exit 0
