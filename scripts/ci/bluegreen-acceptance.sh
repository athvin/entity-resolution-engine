#!/usr/bin/env bash
# Run the blue/green zero-downtime acceptance criterion against a live
# namespace, and MEASURE it rather than eyeballing it (#656 criteria 1 and 2,
# re-measured properly by #1577).
#
# WHY A SCRIPT AND NOT A RUNBOOK. The blue/green stack shipped across 14 pull
# requests, each verified by content on `main`, and the end-to-end criterion the
# plan specified was never run — because running it by hand is a dozen commands
# with a timing-sensitive loop in the middle, which is exactly the shape of
# thing that stays un-run. The claim "zero-downtime cutover" is a measurement,
# so it needs something that can be re-run after any change to the deploy path.
#
# WHAT IT ASSERTS, AND WHAT THE FIRST VERSION GOT WRONG. The measuring is done
# by the in-cluster deploy probe (scripts/ci/deploy-probe.sh), which opens a
# NEW connection per request through the live Services and checks documents,
# their assets, assets held from before the flip, `/v1` reads, a slow export
# stream and back-to-back runs. The first version of this script looped
# through `kubectl port-forward svc/er-web` instead. A port-forward binds ONE
# pod when it starts and stays on it, so that loop measured the old colour the
# whole time: its "116 requests, 0 non-2xx" (#811) was true and never crossed
# the flip. It also skipped `/_next/static` deliberately, calling a stale-asset
# 404 an expected residual; the probe counts it, because a customer holding the
# old page sees it (#1586 is the fix).
#
# THE CONCURRENCY GUARD IS LOAD-BEARING. `deploy.yml` performs its own
# three-phase cutover against this namespace on every qualifying merge, so a
# merge landing mid-window would move the colour under the probe and the
# measurement would be of two actors, not one. The Helm revision is recorded
# before and after and must only have advanced by this script's own upgrades.
# A mismatch aborts rather than reporting a number nobody can trust.
#
# IT DOES NOT RETIRE THE OLD COLOUR. `deploy-retire-colour.sh` scales the old
# colour to zero after a verified cutover; this script leaves both colours up so
# the rollback it measures is the cheap one (a selector move). That is the state
# the issue's criterion 2 describes, and it is NOT the steady state — see the
# note this script prints at the end.
#
# Inputs (env):
#   CI_NAMESPACE  namespace to exercise (default `ci`)
#   SETTLE        seconds to keep probing after the flip returns (default 60)
#   plus deploy-probe.sh's own (BULK_ROWS, RUNS, SETUP_TIMEOUT, …)
# Run:  bash scripts/ci/bluegreen-acceptance.sh
# Exit: 0 criterion met · 1 criterion failed · 2 could not run
set -uo pipefail

cd "$(cd "$(dirname "$0")/../.." && pwd)" || exit 2

NS="${CI_NAMESPACE:-ci}"
SETTLE="${SETTLE:-60}"
CHART=infra/k8s/charts/er-platform
RELEASE=er-platform
export CI_NAMESPACE="$NS"

say() { printf '\n── %s\n' "$1"; }
die() {
	printf 'bluegreen-acceptance: %s\n' "$1" >&2
	exit 2
}

command -v kubectl >/dev/null || die "kubectl is not on PATH"
command -v helm >/dev/null || die "helm is not on PATH"
kubectl -n "$NS" get svc er-web >/dev/null 2>&1 || die "no svc/er-web in namespace $NS"

colour_of() {
	kubectl -n "$NS" get "svc/$1" \
		-o jsonpath='{.spec.selector.er\.dupezero\.com/color}' 2>/dev/null
}
revision_of() {
	helm list -n "$NS" -o json 2>/dev/null |
		python3 -c 'import json,sys; print(next(r["revision"] for r in json.load(sys.stdin) if r["name"]=="'"$RELEASE"'"))'
}

LIVE="$(colour_of er-web)"
[ -n "$LIVE" ] || die "svc/er-web has no colour selector; is this the blue/green chart?"
case "$LIVE" in
blue) TARGET=green ;;
green) TARGET=blue ;;
*) die "unexpected live colour '$LIVE'" ;;
esac
REV0="$(revision_of)"
[ -n "$REV0" ] || die "could not read the $RELEASE helm revision"

say "live=$LIVE target=$TARGET  helm revision=$REV0  namespace=$NS"

# Identical digests isolate the cutover itself (a failure cannot be the new
# build); different digests are what a real release looks like. The probe
# handles both: with one web build it relies on the `flip` mark below.
vals="$(helm get values "$RELEASE" -n "$NS" -o json 2>/dev/null)" || die "could not read helm values"
same="$(printf '%s' "$vals" | python3 -c '
import json,sys
v=json.load(sys.stdin)["color"]
b,g=v["blue"],v["green"]
print("same" if (b["api"]["digest"],b["web"]["digest"])==(g["api"]["digest"],g["web"]["digest"]) else "differ")')"
printf 'image digests across colours: %s\n' "$same"

# --- the probe, before anything moves ----------------------------------------
say "starting the deploy probe"
PROBE_ID="bg-$(date -u +%Y%m%d%H%M%S)"
export PROBE_ID
bash scripts/ci/deploy-probe.sh start || die "the deploy probe did not start"
mark() { bash scripts/ci/deploy-probe.sh mark "$1" || die "could not mark $1"; }

# --- bring the inactive colour up ------------------------------------------
mark scale-up
say "scaling $TARGET up (the steady state retires it, so this is phase 1)"
helm upgrade "$RELEASE" "$CHART" --namespace "$NS" --reuse-values \
	--set "color.$TARGET.replicas=1" --atomic --wait --timeout 10m >/dev/null ||
	die "could not scale $TARGET up"
kubectl -n "$NS" rollout status "deploy/web-api-$TARGET" --timeout=5m >/dev/null ||
	die "$TARGET did not become ready"
printf '%s is ready\n' "$TARGET"

# --- smoke the inactive colour through its PREVIEW service -----------------
# Through preview, because the live Services still point at $LIVE. If the new
# colour cannot serve before the flip, the flip must not happen. One request
# through a port-forward is fine HERE: it asks one pod one question, which is
# exactly what a port-forward is good for.
say "smoking $TARGET through svc/er-web-preview"
# Port 3000, not 80: svc/er-web exposes the container port directly.
kubectl -n "$NS" port-forward svc/er-web-preview 18081:3000 >/dev/null 2>&1 &
PF_PREVIEW=$!
trap 'kill $PF_PREVIEW 2>/dev/null' EXIT
sleep 4
pre="$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 http://127.0.0.1:18081/login || echo 000)"
kill $PF_PREVIEW 2>/dev/null
printf 'preview /login -> %s\n' "$pre"
case "$pre" in
2* | 3*) ;;
*) die "$TARGET does not serve through preview (got $pre); refusing to cut over" ;;
esac

# --- the cutover: one field on two Services --------------------------------
mark flip
say "cutting over $LIVE -> $TARGET"
flip_start=$(date -u +%s)
# --no-hooks, as deploy-cutover.py flips: the schema hooks already ran when
# $TARGET came up, and a flip that re-ran them would measure a cutover no
# real deploy performs.
helm upgrade "$RELEASE" "$CHART" --namespace "$NS" --reuse-values --no-hooks \
	--set "color.active=$TARGET" --atomic --wait --timeout 10m >/dev/null
flip_rc=$?
flip_end=$(date -u +%s)
printf 'helm upgrade returned %s after %ss\n' "$flip_rc" "$((flip_end - flip_start))"

printf 'letting the probe run %ss past the flip\n' "$SETTLE"
sleep "$SETTLE"

now="$(colour_of er-web)"
printf 'svc/er-web now selects: %s\n' "$now"

# --- the concurrency guard -------------------------------------------------
REV1="$(revision_of)"
printf 'helm revision: %s -> %s (expected +2 from this script)\n' "$REV0" "$REV1"
if [ "$REV1" != "$((REV0 + 2))" ]; then
	bash scripts/ci/deploy-probe.sh stop >/dev/null 2>&1 || true
	printf 'bluegreen-acceptance: ANOTHER ACTOR CHANGED THE RELEASE mid-window.\n' >&2
	printf 'deploy.yml performs its own cutover on a qualifying merge, so this\n' >&2
	printf 'measurement is of two actors and must not be reported. Re-run when quiet.\n' >&2
	exit 2
fi

# --- the verdict -----------------------------------------------------------
say "results"
bash scripts/ci/deploy-probe.sh stop
probe_rc=$?

printf '\nNOTE: both colours are still running, so a rollback right now is one\n'
printf 'field moving back and takes seconds:\n'
printf '  helm upgrade %s %s -n %s --reuse-values --set color.active=%s\n' \
	"$RELEASE" "$CHART" "$NS" "$LIVE"
printf 'That is NOT the steady state. deploy-retire-colour.sh scales the old\n'
printf 'colour to zero after a verified cutover, and a rollback after that needs\n'
printf 'the replica count back too — so it costs a pod start, not a selector move.\n'

[ "$now" = "$TARGET" ] || {
	printf '\nFAILED: the cutover did not take\n' >&2
	exit 1
}
case "$probe_rc" in
0) printf '\nPASSED: cutover %s -> %s with the probe reporting no failures\n' "$LIVE" "$TARGET" ;;
1) printf '\nFAILED: the probe saw failures across the cutover (above)\n' >&2 && exit 1 ;;
*) printf '\nFAILED: the probe could not give a verdict (exit %s)\n' "$probe_rc" >&2 && exit 1 ;;
esac
