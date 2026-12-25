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

LIFECYCLE="$BASE_DIR/lifecycle"
for revision in base deprecated removed; do
  mkdir -p "$LIFECYCLE/$revision/entities/zz_lifecycle"
done
cat > "$LIFECYCLE/base/entities/zz_lifecycle/entity.yaml" <<'YAML'
kind: entity
version: 1
name: zz_lifecycle
relation: zz_lifecycle
description: "Synthetic two-store relation proving the deprecation lifecycle."
key: [id]
generate:
  stores: [postgres, duckdb]
  languages: [rust]
columns:
  - { name: id, type: varchar, nullable: false, description: "The id." }
  - { name: legacy, type: varchar, description: "A column being retired." }
  - { name: created_at, type: timestamp, nullable: false, default: "now()", volatile: true, description: "Creation time." }
  - { name: updated_at, type: timestamp, nullable: false, default: "now()", volatile: true, description: "Update time." }
YAML
python3 - "$LIFECYCLE" <<'PY'
from pathlib import Path
import sys
root = Path(sys.argv[1])
base = (root / "base/entities/zz_lifecycle/entity.yaml").read_text()
deprecated = base.replace("columns:\n", "deprecated_columns: [legacy]\ncolumns:\n")
(root / "deprecated/entities/zz_lifecycle/entity.yaml").write_text(deprecated)
removed = deprecated.replace("deprecated_columns: [legacy]\n", "").replace(
    '  - { name: legacy, type: varchar, description: "A column being retired." }\n', ""
)
(root / "removed/entities/zz_lifecycle/entity.yaml").write_text(removed)
PY
cd "$ROOT/rust"
for store in postgres duckdb; do
  cargo run -q -p er-entity-cli -- catalog-diff \
    --root "$LIFECYCLE/deprecated" --base "$LIFECYCLE/base" --store "$store"
  cargo run -q -p er-entity-cli -- catalog-diff \
    --root "$LIFECYCLE/removed" --base "$LIFECYCLE/deprecated" --store "$store"
  set +e
  output=$(cargo run -q -p er-entity-cli -- catalog-diff \
    --root "$LIFECYCLE/removed" --base "$LIFECYCLE/base" --store "$store" 2>&1)
  status=$?
  set -e
  if [[ $status -eq 0 || $output != *'column legacy was removed'* ]]; then
    printf '%s\n' "$output" >&2
    printf 'catalog-diff self-test: %s allowed deprecation and removal in one revision\n' "$store" >&2
    exit 1
  fi
done
printf 'catalog-diff self-test: deprecate then remove passed on both stores; one-step removal failed\n'
cd "$ROOT"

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
