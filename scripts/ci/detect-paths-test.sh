#!/usr/bin/env bash
# Self-test for the path classifier used by rust.yml's detect job.
set -uo pipefail

cd "$(dirname "$0")/../.." || exit 2
# shellcheck source=scripts/ci/detect-paths.sh
. scripts/ci/detect-paths.sh

pass=0
fail=0

expect() {
	local name=$1 want=$2
	shift 2
	local got
	got="$(printf '%s\n' "$@" | detect_classify | tr '\n' ' ' | sed 's/ $//')"
	if [ "$got" = "$want" ]; then
		pass=$((pass + 1))
		printf 'ok   %s\n' "$name"
	else
		fail=$((fail + 1))
		printf 'FAIL %s\n       want: %s\n        got: %s\n' "$name" "$want" "$got"
	fi
}

ALL='code=true erd=true empty=false'
NONE='code=false erd=false empty=false'
EMPTY='code=false erd=false empty=true'
ERD='code=false erd=true empty=false'

expect 'a rust source change' "$ALL" 'rust/crates/er-match/src/lib.rs'
expect 'a manifest change' "$ALL" 'rust/Cargo.toml'
expect 'an entity yaml' "$ALL" 'entities/orgs/entity.yaml'
expect 'the frontend' "$NONE" 'frontend/src/app/page.tsx'
expect 'marketing page' "$NONE" 'frontend/src/app/(marketing)/page.tsx'
expect 'marketing layout' "$NONE" 'frontend/src/app/(marketing)/layout.tsx'
expect 'marketing demo' "$NONE" 'frontend/src/components/marketing/demo/flow-demo.tsx'
expect 'marketing browser coverage' "$NONE" 'frontend/tests/functional/marketing-interactions.spec.ts'
expect 'marketing visual baseline' "$NONE" 'frontend/tests/functional/marketing.spec.ts-snapshots/hero.png'
expect 'marketing social image' "$NONE" 'frontend/src/app/opengraph-image.png'
expect 'marketing and shared shell' "$NONE" 'frontend/src/app/(marketing)/page.tsx' 'frontend/src/app/layout.tsx'
expect 'marketing and backend' "$ALL" 'frontend/src/components/marketing/hero.tsx' 'rust/Cargo.lock'
for path in frontend/src/app/globals.css frontend/src/proxy.ts frontend/package.json frontend/pnpm-lock.yaml frontend/src/lib/api/openapi.json frontend/src/lib/api/openapi.public.json frontend/src/lib/pricing/reference.json frontend/src/lib/entities/bindings/Entity.ts frontend/drizzle/meta/0000_snapshot.json frontend/drizzle/0010_backfill_super_admin_source.sql frontend/src/components/settings/webhooks-content.tsx frontend/src/components/marketing-shared.tsx 'frontend/src/app/(marketing)/api/route.ts' frontend/tests/functional/marketing.spec.ts.extra; do
	case "$path" in
	frontend/src/lib/api/*|frontend/src/lib/pricing/reference.json) expected="$ALL" ;;
	frontend/src/lib/entities/*|frontend/drizzle/*) expected="$ERD" ;;
	*) expected="$NONE" ;;
	esac
	expect "frontend path: $path" "$expected" "$path"
done
expect 'the skills gate itself' "$ALL" 'scripts/skills-check.sh'
expect 'the classifier itself (fail-safe)' "$ALL" 'scripts/ci/detect-paths.sh'
expect 'this test (fail-safe)' "$ALL" 'scripts/ci/detect-paths-test.sh'
expect 'rust.yml itself' "$ALL" '.github/workflows/rust.yml'
expect 'frontend.yml itself' "$ALL" '.github/workflows/frontend.yml'
expect 'a devcontainer lifecycle script' "$ALL" 'scripts/devcontainer-postcreate.sh'
expect 'the devcontainer detect helper' "$ALL" 'scripts/ci/devcontainer-detect.sh'
expect 'a skill ref AND a rust file' "$ALL" '.claude/skills/frontend-testing/references/frontend-testing.md' 'rust/crates/er-match/src/lib.rs'
expect 'a skill AND a rust file' "$ALL" '.claude/skills/entity-framework/SKILL.md' 'rust/Cargo.lock'
expect 'a hook AND a rust file' "$ALL" 'scripts/hooks/aws-write-guard.sh' 'rust/crates/er-match/src/lib.rs'
expect 'a pull request that changes nothing' "$EMPTY"
expect 'a skill body only' "$NONE" '.claude/skills/frontend-testing/SKILL.md'
expect 'a skill eval only' "$NONE" '.claude/skills/rust-conventions/evals.md'
expect 'several prose skill references' "$NONE" \
	'.claude/skills/frontend-testing/references/frontend-testing.md' \
	'.claude/skills/frontend-testing/references/tiers-and-thresholds.md'
expect 'terraform only' "$NONE" 'infra/terraform/envs/dev/main.tf'
expect 'a tf ci helper' "$NONE" 'scripts/ci/tf-helpers.sh'
expect 'the aws write-guard hook' "$NONE" 'scripts/hooks/aws-write-guard.sh'
expect 'an agentic workflow' "$NONE" '.github/workflows/ci-triage.md'
expect 'its compiled lock' "$NONE" '.github/workflows/ci-triage.lock.yml'
expect 'infra.yml' "$NONE" '.github/workflows/infra.yml'
expect 'the devcontainer image' "$NONE" '.devcontainer/Dockerfile'
expect 'its devcontainer.json' "$NONE" '.devcontainer/devcontainer.json'
expect 'devcontainer.yml' "$NONE" '.github/workflows/devcontainer.yml'
expect 'the whole devcontainer change' "$NONE" \
	'.devcontainer/Dockerfile' '.devcontainer/devcontainer.json' \
	'.github/workflows/devcontainer.yml'
expect 'a bridged skill entry' "$NONE" '.agents/skills/entity-framework'
expect 'the whole skills bridge' "$NONE" '.agents/skills/entity-framework' '.agents/skills/rust-conventions'
expect 'the generated ERD' "$ERD" '.claude/skills/entity-framework/references/erd.md'
expect 'the ERD plus prose' "$ERD" \
	'.claude/skills/entity-framework/references/erd.md' '.claude/skills/frontend-testing/SKILL.md'

echo "---"
echo "pass=$pass fail=$fail"
if [ "$pass" -eq 0 ]; then
	echo 'FAIL asserted nothing' >&2
	exit 2
fi
[ "$fail" -eq 0 ] || exit 1
echo "detect-paths: ok"
