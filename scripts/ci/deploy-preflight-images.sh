#!/usr/bin/env bash
# Read active planning digests through the candidate control-plane image and
# prove every image remains pullable before templates are retained or cut over.
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${NEW_API:?NEW_API must name the candidate API digest}"
: "${AWS_REGION:=us-east-2}"

sha="${DEPLOY_SHA:-${NEW_API#sha256:}}"
job="er-image-preflight-${sha:0:12}"
image="${ECR:-797781631727.dkr.ecr.us-east-2.amazonaws.com}/er-api@$NEW_API"
kubectl -n "$CI_NAMESPACE" delete job "$job" --ignore-not-found >/dev/null
trap 'kubectl -n "$CI_NAMESPACE" delete job "$job" --ignore-not-found >/dev/null' EXIT
# Job pod templates are immutable after creation, and the CronJob's command
# must not mask the discovery subcommand. Rewrite both before creating it.
kubectl -n "$CI_NAMESPACE" create job "$job" --from=cronjob/er-tenant-drift \
	--dry-run=client -o json |
	python3 -c 'import json, sys
document = json.load(sys.stdin)
container = document["spec"]["template"]["spec"]["containers"][0]
container["image"] = sys.argv[1]
container["command"] = ["er-server"]
container["args"] = ["active-image-digests"]
json.dump(document, sys.stdout)' "$image" |
	kubectl -n "$CI_NAMESPACE" create -f - >/dev/null

deadline=$((SECONDS + ${PREFLIGHT_TIMEOUT_SECONDS:-300}))
while :; do
  succeeded="$(kubectl -n "$CI_NAMESPACE" get job "$job" -o jsonpath='{.status.succeeded}')"
  failed="$(kubectl -n "$CI_NAMESPACE" get job "$job" -o jsonpath='{.status.failed}')"
  [ "${succeeded:-0}" -eq 0 ] || break
  if [ "${failed:-0}" -gt 0 ]; then
    kubectl -n "$CI_NAMESPACE" logs "job/$job" >&2
    echo "::error::active image discovery failed" >&2
    exit 1
  fi
  if [ "$SECONDS" -ge "$deadline" ]; then
    echo "::error::active image discovery did not finish within ${PREFLIGHT_TIMEOUT_SECONDS:-300}s" >&2
    exit 1
  fi
  sleep 5
done

logs="$(kubectl -n "$CI_NAMESPACE" logs "job/$job")"
digests="$(printf '%s\n' "$logs" | awk '/^sha256:/' | sort -u | paste -sd, -)"
check_digests="$(printf '%s\n' "$digests" "$NEW_API" | sort -u | paste -sd, -)"
printf '%s\n' "$logs" >&2
for digest in ${check_digests//,/ }; do
  aws ecr batch-get-image --repository-name er-api \
    --image-ids "imageDigest=$digest" --region "$AWS_REGION" --output json >/dev/null
  printf 'pullable: %s\n' "$digest" >&2
done
if [ -n "${GITHUB_ENV:-}" ]; then
  printf 'RETAINED_DIGESTS=%s\n' "$digests" >>"$GITHUB_ENV"
fi
printf '%s' "$digests"
