#!/usr/bin/env bash
# An isolated test stack, never the existing developer fleet.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/er-duckfleet-isolation-source.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
revision=d3a2ec72394b7c26c41daac1954e0608a8ecbffb
git init -q "$scratch/upstream"
git -C "$scratch/upstream" remote add origin https://github.com/athvin/duck-fleet.git
git -C "$scratch/upstream" fetch --depth 1 origin "$revision"
git -C "$scratch/upstream" checkout --detach FETCH_HEAD
# uv supplies Python 3.12 and the discovery-only packages in a throwaway env.
uv run --no-project --python 3.12 --with-requirements "$ROOT/scripts/duckfleet/requirements.txt" \
  "$ROOT/scripts/duckfleet/isolation.py" --source "$scratch/upstream" --output "${1:-$ROOT/artifacts/duckfleet/isolation.json}"
