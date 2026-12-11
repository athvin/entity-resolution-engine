#!/usr/bin/env bash
set -euo pipefail

ROOT=${ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}
BASE_SHA=${BASE_SHA:-origin/main}
BASE_DIR=${BASE_DIR_OVERRIDE:-$(mktemp -d)}

if [[ -z ${BASE_DIR_OVERRIDE:-} ]]; then
  trap 'rm -rf "$BASE_DIR"' EXIT
  if ! git -C "$ROOT" cat-file -e "$BASE_SHA^{commit}" 2>/dev/null; then
    # The self-test removes its shallow checkout as soon as this fetch returns.
    git -C "$ROOT" fetch --no-auto-maintenance --depth=1 origin "$BASE_SHA"
  fi
  git -C "$ROOT" archive "$BASE_SHA" entities | tar -x -C "$BASE_DIR"
fi
approved=()
if [[ -n ${ALLOW_BREAKING:-} ]]; then
  read -r -a approved <<< "$ALLOW_BREAKING"
fi
args=()
for relation in ${approved[@]+"${approved[@]}"}; do
  args+=(--allow-breaking "$relation")
done

cd "$ROOT/rust"
for store in postgres duckdb; do
  cargo run -q -p er-entity-cli -- catalog-diff \
    --root "$ROOT" --base "$BASE_DIR" --store "$store" ${args[@]+"${args[@]}"}
done
