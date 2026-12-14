#!/usr/bin/env bash
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${TARGET:?TARGET must name the inactive colour}"

kubectl -n "$CI_NAMESPACE" exec "deploy/web-api-$TARGET" -c er-server -- \
	er-server migrate --plan --json
