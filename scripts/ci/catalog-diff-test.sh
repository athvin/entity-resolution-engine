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
