#!/usr/bin/env bash
# Smoke-test the inactive colour THROUGH ITS PREVIEW SERVICES.
#
# The preview Services select the inactive colour. Hitting the live ones would
# test what is already in production and pass for the wrong reason — the
# failure that would make this whole blue/green mechanism decorative without
# looking broken. So the hostnames here are `er-api-preview` and
# `er-web-preview`, never the live names.
#
# Readiness already proves er-server reached the control plane and the BFF
# reached er-server (#437 pointed both probes at checks that can fail). This
# adds the one thing a probe cannot: that the answer arrives THROUGH A
# SERVICE, over the network path a real request takes.
#
# Run as a pod in the namespace rather than with `kubectl port-forward`: a
# forward would prove the pod answers, not that the Service routes to it,
# which is the only thing in question here.
#
# The inner script is single-quoted and runs in the curl image's `sh`, so it
# must stay POSIX. The response codes belong to the pod's shell.
#
# Inputs (env): CI_NAMESPACE, TARGET (the colour, for the closing line),
# GITHUB_RUN_ID (names the pod so concurrent runs cannot collide).
# Run: bash scripts/ci/deploy-smoke-preview.sh
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${TARGET:?TARGET must name the colour under test}"

# Take the expected digest from the image's own compiled files, then read
# the same lazily loaded script through the other colour's HTTP listener.
workspace_palette() {
    kubectl -n "$CI_NAMESPACE" exec "deployment/web-api-$1" -c er-server -- \
        sh -ec 'cd /workspace/assets && sha256sum command-palette-*.js'
}
target_palette="$(workspace_palette "$TARGET")"
live_palette=""
if [[ "${LIVE_BROWSER:-false}" == true ]]; then
    live_palette="$(workspace_palette "${LIVE:?live colour is required}")"
fi

kubectl -n "$CI_NAMESPACE" run "smoke-${GITHUB_RUN_ID:-local}" --rm -i --restart=Never \
	--image=curlimages/curl:8.11.1 --quiet -- \
	sh -ec '
	  check_asset() {
	    service=$1
	    checksum=$2
	    name=${checksum#*  }
	    digest=${checksum%% *}
	    case "$name" in command-palette-*.js) ;; *) exit 1 ;; esac
	    curl -fsS --compressed --max-time 15 --output /tmp/asset "http://$service:8002/app-assets/assets/$name"
	    echo "$digest  /tmp/asset" | sha256sum -c -
	    echo "$service served the original bytes of $name"
	  }
	  check_asset er-browser-preview "$1"
	  if [ -n "$2" ]; then
	    check_asset er-browser-preview "$2"
	    check_asset er-browser "$1"
	  fi
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/readyz)
	  echo "er-browser-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/app-api/auth/session)
	  echo "er-browser-preview /app-api/auth/session without a session -> $code"
	  [ "$code" = "401" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/preview/settings/usage)
	  echo "er-browser-preview workspace without a session -> $code"
	  [ "$code" = "307" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-customer-api-preview:8001/readyz)
	  echo "er-customer-api-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-api-preview:8000/readyz)
	  echo "er-api-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-web-preview:3000/api/healthz)
	  echo "er-web-preview /api/healthz -> $code"
	  [ "$code" = "200" ] || exit 1
	  # An absent cookie would short-circuit in the web adapter. An unissued
	  # cookie exercises the Rust session lookup and its PostgreSQL schema.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    --cookie "er_session=unissued-deployment-readiness-cookie" http://er-web-preview:3000/api/auth/session)
	  echo "er-web-preview /api/auth/session (unissued cookie) -> $code"
	  [ "$code" = "401" ] || exit 1
	  # An unissued session cannot change state. Checking the private route
	  # here also distinguishes the new Rust handler from the prior image.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    -X DELETE -H "Authorization: Session unissued-deployment-readiness-cookie" \
	    http://er-api-preview:8000/internal/web/impersonation)
	  echo "er-api-preview /internal/web/impersonation (unissued session) -> $code"
	  [ "$code" = "401" ] || exit 1
	  # The new browser adapter asks Rust to validate this empty JSON object.
	  # It cannot create a session, send mail, or touch an existing account.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    -H "Content-Type: application/json" --data "{}" http://er-web-preview:3000/api/auth/login)
	  echo "er-web-preview /api/auth/login (empty credentials) -> $code"
	  [ "$code" = "422" ] || exit 1
	' sh "$target_palette" "$live_palette"
echo "the $TARGET colour serves through its own Services"
