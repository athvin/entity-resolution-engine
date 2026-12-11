#!/usr/bin/env bash
set -euo pipefail

ROOT=${ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}
export ROOT
BASE_DIR=$(mktemp -d)
trap 'rm -rf "$BASE_DIR"' EXIT

git -C "$ROOT" archive HEAD entities | tar -x -C "$BASE_DIR"
mkdir -p "$BASE_DIR/entities/zz_incompatible"
cat > "$BASE_DIR/entities/zz_incompatible/entity.yaml" <<'YAML'
kind: entity
version: 1
name: zz_incompatible
relation: zz_incompatible
description: "Synthetic relation proving the revision gate fails closed."
key: [id]
generate:
  stores: [postgres]
  languages: [rust]
columns:
  - { name: id, type: varchar, nullable: false, description: "The id." }
  - { name: created_at, type: timestamp, nullable: false, default: "now()", volatile: true, description: "Creation time." }
  - { name: updated_at, type: timestamp, nullable: false, default: "now()", volatile: true, description: "Update time." }
YAML

set +e
output=$(BASE_DIR_OVERRIDE="$BASE_DIR" BASE_SHA=HEAD bash "$ROOT/scripts/ci/catalog-diff.sh" 2>&1)
status=$?
set -e
if [[ $status -eq 0 ]]; then
  printf '%s\n' "$output" >&2
  printf 'catalog-diff self-test: a removed relation passed without approval\n' >&2
  exit 1
fi
if [[ $output != *'public.zz_incompatible'* ]]; then
  printf '%s\n' "$output" >&2
  printf 'catalog-diff self-test: failure did not name the removed relation\n' >&2
  exit 1
fi

ALLOW_BREAKING=public.zz_incompatible BASE_DIR_OVERRIDE="$BASE_DIR" bash "$ROOT/scripts/ci/catalog-diff.sh"
printf 'catalog-diff self-test: unapproved removal failed and exact approval passed\n'

SHALLOW=$(mktemp -d)
trap 'rm -rf "$BASE_DIR" "$SHALLOW"' EXIT
if ! BASE_SHA=$(git -C "$ROOT" rev-parse HEAD^ 2>/dev/null); then
  git -C "$ROOT" fetch --deepen=1 origin HEAD
  BASE_SHA=$(git -C "$ROOT" rev-parse HEAD^)
fi
git clone --quiet --depth=1 "file://$ROOT" "$SHALLOW"
if git -C "$SHALLOW" cat-file -e "$BASE_SHA^{commit}" 2>/dev/null; then
  printf 'catalog-diff self-test: shallow clone unexpectedly contains the base\n' >&2
  exit 1
fi
mkdir -p "$SHALLOW/.test-bin"
cat > "$SHALLOW/.test-bin/cargo" <<'SH'
#!/bin/sh
exit 0
SH
chmod +x "$SHALLOW/.test-bin/cargo"
trace="$SHALLOW/.fetch-trace"
GIT_TRACE2_EVENT="$trace" PATH="$SHALLOW/.test-bin:$PATH" ROOT="$SHALLOW" BASE_SHA="$BASE_SHA" \
  bash "$ROOT/scripts/ci/catalog-diff.sh"
test -s "$trace"
if grep -Eq '"event":"child_start".*"argv":\[[^]]*"maintenance"' "$trace"; then
  printf 'catalog-diff self-test: fetched in a disposable checkout with automatic maintenance\n' >&2
  exit 1
fi
printf 'catalog-diff self-test: a shallow checkout fetched its missing base\n'
