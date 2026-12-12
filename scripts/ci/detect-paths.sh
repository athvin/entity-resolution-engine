# Path classification for `rust.yml`'s `detect` job. Sourced, not executed.
#
# DETECT_EXEMPT covers paths the backend gate never reads. The ungated skills
# and workflow-pin jobs inspect the agent and workflow paths separately. Named
# workflow exemptions never include rust.yml, frontend.yml, or images.yml, since
# changing a gate must run that gate. Add exemptions only with evidence that no
# gated job reads the path.

DETECT_EXEMPT='^(\.claude/|\.agents/|\.devcontainer/|infra/terraform/|scripts/ci/tf-|scripts/hooks/|\.github/aw/|\.github/workflows/((infra|drift|devcontainer)\.yml$|shared/|agentics-maintenance\.yml$|[A-Za-z0-9._-]+\.md$|[A-Za-z0-9._-]+\.lock\.yml$))'

# shellcheck source=scripts/ci/marketing-paths.sh
. "$(dirname "${BASH_SOURCE[0]}")/marketing-paths.sh"
DETECT_EXEMPT="$DETECT_EXEMPT|^frontend/"

# Generated artifacts verified by the entity gate.
DETECT_ERD='^(frontend/src/lib/entities/|frontend/drizzle/)|^\.claude/skills/entity-framework/references/erd\.md$'

# Frontend files whose contracts are also consumed by the Rust gate.
DETECT_CONTRACT='^frontend/(public/samples/meridian-sample-(person|account)\.csv$|src/lib/api/(openapi(\.public)?\.json|schema\.d\.ts|envelopes\.json)$|src/lib/pricing/reference\.json$|tests/mock-erserver/)'
DETECT_COUPLED='^(frontend/src/lib/entities/|frontend/drizzle/)|^\.claude/skills/entity-framework/references/erd\.md$'
DETECT_COUPLED="$DETECT_COUPLED|$DETECT_CONTRACT"

# Emit code, erd, and empty classifications for newline-separated paths.
detect_classify() {
	local changed noncode erd_n contracts
	changed="$(cat)"

	if [ -z "$changed" ]; then
		printf 'code=false\nerd=false\nempty=true\n'
		return
	fi

	noncode="$(printf '%s\n' "$changed" | grep -cvE "$DETECT_EXEMPT" || true)"
	erd_n="$(printf '%s\n' "$changed" | grep -cE "$DETECT_ERD" || true)"
	contracts="$(printf '%s\n' "$changed" | grep -cE "$DETECT_CONTRACT" || true)"
	if [ "${noncode:-0}" -gt 0 ] || [ "${contracts:-0}" -gt 0 ]; then
		printf 'code=true\nerd=true\nempty=false\n'
		return
	fi

	printf 'code=false\n'
	[ "${erd_n:-0}" -gt 0 ] && printf 'erd=true\n' || printf 'erd=false\n'
	printf 'empty=false\n'
}
