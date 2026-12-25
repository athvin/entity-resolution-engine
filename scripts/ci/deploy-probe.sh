#!/usr/bin/env bash
# Run the deploy probe (scripts/ci/deploy-probe.mjs, #1577) as an in-cluster
# Job around a blue/green deploy, and report its verdict. deploy.yml runs it
# around every dev deploy (#1578):
#
#   bash scripts/ci/deploy-probe.sh launch        # create the Job; returns at once
#   … the steps that need no probe yet …
#   bash scripts/ci/deploy-probe.sh wait          # until setup is done and it probes
#   bash scripts/ci/deploy-probe.sh mark <phase>  # at each phase; `flip` is special
#   … deploy inactive colour, smoke, cut over, retire …
#   bash scripts/ci/deploy-probe.sh stop          # settle, drain, judge, report
#
# `start` is `launch` then `wait`, for a probe run by hand.
#
# MARKS. Each failure in the verdict is placed in the phase it happened in, and
# a `flip` mark is what lets the verdict count the cutover as crossed when both
# colours serve the same web build (a backend-only release reuses the er-web
# image, so the page's build id cannot tell the colours apart). deploy.yml
# marks deploy-inactive, smoke, cutover and retire; deploy-cutover.py marks
# `flip` (and `flip-back` on a rollback) at the selector change itself.
#
# THE VERDICT IS JUDGED. `stop` looks up the tickets in deploy-probe.mjs's
# KNOWN_GAPS and passes the open ones to `report`. A failure a known gap
# covers is excused only while its ticket is open, so the deploy is red only
# for something new, and turns red again if a fix that closed its ticket did
# not hold. See KNOWN_GAPS for the reasoning.
#
# SOFT MODE (DEPLOY_PROBE_SOFT=1, set by deploy.yml). `launch`, `wait` and
# `mark` never fail the step they run in. The probe measures a deploy and
# must not be able to stop one: a broken probe would otherwise block the
# release that fixes it. The failure is recorded in $GITHUB_ENV as
# DEPLOY_PROBE_BROKEN instead, and `stop`, the verdict step at the end of the
# job, reports it and fails. A first install, with nothing serving yet, is
# recorded as DEPLOY_PROBE_SKIPPED, and `stop` reports the skip and passes.
#
# WHY A JOB IN THE NAMESPACE. Every probe request must open a NEW connection
# to the Service so it is routed afresh — the property `kubectl port-forward`
# cannot give (it binds one pod and stays there, which is why the old
# acceptance loop never crossed a flip). A pod beside the app reaches the same
# ClusterIPs the ingress does.
#
# TWO CONTAINERS, SCOPED CREDENTIALS. The init container `setup` is the only place
# the operator token is mounted: it ensures the canary org (`deploy-canary`), seeds
# it through the tenant-public API, and mints the probe key into an emptyDir.
# The `probe` container holds only that key and, for the flip-back drill, an
# absolute-expiry viewer session for the assistant. Admin keys revoke themselves;
# `stop` revokes a viewer key through the current web pod's operator credential.
# No ServiceAccount token is mounted in either.
#
# Inputs (env):
#   CI_NAMESPACE     namespace to probe (default `ci`)
#   PROBE_ID         names the Job (default gh-<run id>-<attempt> under GitHub
#                    Actions, else a timestamp); `launch` appends it to
#                    $GITHUB_ENV as DEPLOY_PROBE_ID; the other commands read either
#   PROBE_IMAGE      image to run node in (default: the live colour's er-web)
#   BULK_ROWS        synthetic rows behind the slow export (default 100000;
#                    seeded once per namespace, 0 disables the stream check)
#   RUNS             on|off — back-to-back runs during the window (default on)
#   ASSISTANT_STREAM on|off — arm a real assistant SSE response at each flip
#   EXPECT_FLIPBACK  1 = require export, run and assistant across flip-back,
#                    plus flip-restored, rather than accepting a forward-only proof
#   PROBE_KEY_ROLE   admin|viewer — probe credential (default admin; prod viewer)
#   WEB_URL/API_URL  public probe edges; setup always uses the internal API
#   CUSTOMER_API_URL customer edge (default internal Service)
#   CANARY_MODE      byo|auto — how the canary org is made (default byo, which
#                    is dev `ci`: no ER_PROVISION_MODE there, so the org carries
#                    a file-backed lake on the `er-efs` volume, and setup alone
#                    mounts that volume to create it); auto when the server
#                    provisions from its deployment profile
#   MAX_SECONDS      hard stop for the probe loop (default 5400)
#   SETUP_TIMEOUT    seconds to wait for setup (default 3600: the FIRST setup
#                    in a namespace resolves the bulk corpus; later ones reuse it)
#   STOP_TIMEOUT     seconds to wait for the drain after `stop` (default 2400)
#   RETIRED_COLOUR   `stop` first waits for this colour's pods to be gone, then
#                    SETTLE_SECONDS more (default 30), so a download the retire
#                    cut is seen before the stop turns it into a fast drain
#   DEPLOY_PROBE_SOFT  1 = soft mode, above
# Exit: 0 pass (or only known gaps) · 1 failures · 3 inconclusive (flip not
# observed) · 2 could not run
set -euo pipefail

SELF="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(cd "$(dirname "$0")/../.." && pwd)"

NS="${CI_NAMESPACE:-ci}"
CMD="${1:-}"
die() {
	printf 'deploy-probe: %s\n' "$1" >&2
	# Soft mode reads the reason back from here (see `soft`).
	[ -z "${DEPLOY_PROBE_DIE_FILE:-}" ] || printf '%s\n' "$1" >"$DEPLOY_PROBE_DIE_FILE"
	[ "$CMD" != stop ] || summary "### ❌ Deploy probe: could not run" "" "$1."
	exit 2
}
# Append lines to the job summary, when there is one.
summary() {
	[ -z "${GITHUB_STEP_SUMMARY:-}" ] || printf '%s\n' "$@" >>"$GITHUB_STEP_SUMMARY"
}
env_out() {
	[ -z "${GITHUB_ENV:-}" ] || printf '%s=%s\n' "$1" "$2" >>"$GITHUB_ENV"
}

publish_verdict() {
	local rc="$1" value=1
	[ "$rc" -ne 0 ] || value=0
	aws cloudwatch put-metric-data --namespace ER/Deploy \
		--metric-data "MetricName=CanaryFailures,Value=$value,Unit=Count" \
		--region "${AWS_REGION:-us-east-2}"
}

job_name() { printf 'er-deploy-probe-%s' "$1"; }
pod_of() {
	kubectl -n "$NS" get pods -l "job-name=$1" --sort-by=.metadata.creationTimestamp \
		-o jsonpath='{.items[-1:].metadata.name}' 2>/dev/null || true
}

probe_id() {
	if [ -n "${PROBE_ID:-}" ]; then
		printf '%s' "$PROBE_ID"
	elif [ -n "${GITHUB_RUN_ID:-}" ]; then
		printf 'gh-%s-%s' "$GITHUB_RUN_ID" "${GITHUB_RUN_ATTEMPT:-1}"
	else
		date -u +%Y%m%d%H%M%S
	fi
}

# The id `launch` chose. Within one `start` it is LAUNCHED_ID; across steps,
# DEPLOY_PROBE_ID from $GITHUB_ENV.
current_id() { printf '%s' "${LAUNCHED_ID:-${PROBE_ID:-${DEPLOY_PROBE_ID:-}}}"; }

launch() {
	command -v node >/dev/null || die "node is not on PATH"
	# The detector's own test first: a probe that cannot see a page's assets or
	# build id would report a clean deploy it never measured.
	node --test scripts/ci/deploy-probe.test.mjs >/dev/null || die "deploy-probe.test.mjs failed; not launching a probe that cannot see"

	local image="${PROBE_IMAGE:-}"
	if [ -z "$image" ]; then
		local live
		live="$(kubectl -n "$NS" get svc er-web -o jsonpath='{.spec.selector.er\.dupezero\.com/color}' 2>/dev/null || true)"
		if [ -z "$live" ]; then
			# The same reading deploy-read-colour.sh takes as a first install:
			# nothing serves yet, so there is no cutover to measure.
			printf 'deploy-probe: nothing is serving in %s yet (first install); no probe\n' "$NS"
			env_out DEPLOY_PROBE_SKIPPED "first install: nothing was serving in $NS to probe"
			return 0
		fi
		image="$(kubectl -n "$NS" get "deploy/web-api-$live" -o jsonpath='{.spec.template.spec.containers[?(@.name=="er-web")].image}')"
	fi
	[ -n "$image" ] || die "no image to run the probe in"

	# A deploy that was cancelled or timed out never ran its `stop`, and its
	# probe would run on beside this one — two sets of runs on one canary
	# dataset, and a verdict nobody reads. deploy.yml's concurrency group
	# allows one deploy at a time, so any CI-launched probe still active
	# now is such an orphan. Probes started by hand are left alone.
	local orphan
	for orphan in $(kubectl -n "$NS" get jobs -l "app.kubernetes.io/name=er-deploy-probe,er.dupezero.com/probe-origin=github-actions" \
		-o jsonpath='{range .items[?(@.status.active)]}{.metadata.name}{" "}{end}' 2>/dev/null || true); do
		printf 'deploy-probe: deleting %s, left running by an earlier deploy\n' "$orphan"
		kubectl -n "$NS" delete job "$orphan" --ignore-not-found >/dev/null || true
		kubectl -n "$NS" delete configmap "$orphan" --ignore-not-found >/dev/null || true
	done

	local id job origin=manual
	id="$(probe_id)"
	job="$(job_name "$id")"
	[ "${GITHUB_ACTIONS:-}" != true ] || origin=github-actions
	kubectl -n "$NS" create configmap "$job" \
		--from-file=deploy-probe.mjs=scripts/ci/deploy-probe.mjs \
		--from-file=config.yaml=rust/crates/er-cli/tests/fixtures/test.yaml \
		--from-file=crm.csv=fixtures/static/base_10/base/crm.csv \
		--from-file=billing.csv=fixtures/static/base_10/base/billing.csv \
		--from-file=webforms.csv=fixtures/static/base_10/base/webforms.csv \
		--from-file=model_test_v1.json=fixtures/static/model_test_v1.json \
		--from-file=model_test_v1.tf.csv=fixtures/static/model_test_v1.tf.csv \
		--from-file=nickname_variants.csv=rust/crates/er-cli/tests/fixtures/nickname_variants.csv >/dev/null
	kubectl -n "$NS" label configmap "$job" app.kubernetes.io/name=er-deploy-probe >/dev/null

	local setup_timeout="${SETUP_TIMEOUT:-3600}"
	local max="${MAX_SECONDS:-5400}"
	local deadline=$((setup_timeout + max + ${STOP_TIMEOUT:-2400}))
	render_job "$job" "$image" "$deadline" "$origin" | kubectl -n "$NS" apply -f - >/dev/null
	printf 'deploy-probe: launched %s (image %s)\n' "$job" "$image"
	env_out DEPLOY_PROBE_ID "$id"
	LAUNCHED_ID="$id"
}

wait_ready() {
	local id
	id="$(current_id)"
	if [ -z "$id" ]; then
		[ -z "${DEPLOY_PROBE_SKIPPED:-}" ] || return 0
		die "wait needs PROBE_ID (or DEPLOY_PROBE_ID from launch)"
	fi
	local job setup_timeout="${SETUP_TIMEOUT:-3600}"
	job="$(job_name "$id")"
	# Ready = the probe container is running, i.e. setup exited 0. A probe
	# container that has already EXITED was never probing — whatever its code,
	# that is a failure to start, not a fast success.
	local waited=0 pod running ended init_exit
	while :; do
		pod="$(pod_of "$job")"
		if [ -n "$pod" ]; then
			running="$(kubectl -n "$NS" get pod "$pod" -o jsonpath='{.status.containerStatuses[0].state.running.startedAt}' 2>/dev/null || true)"
			[ -z "$running" ] || break
			ended="$(kubectl -n "$NS" get pod "$pod" -o jsonpath='{.status.containerStatuses[0].state.terminated.exitCode}' 2>/dev/null || true)"
			if [ -n "$ended" ]; then
				kubectl -n "$NS" logs "$pod" -c setup --tail=30 >&2 || true
				kubectl -n "$NS" logs "$pod" -c probe --tail=30 >&2 || true
				die "the probe container exited ($ended) before it was told to stop"
			fi
			init_exit="$(kubectl -n "$NS" get pod "$pod" -o jsonpath='{.status.initContainerStatuses[0].state.terminated.exitCode}' 2>/dev/null || true)"
			if [ -n "$init_exit" ] && [ "$init_exit" != "0" ]; then
				kubectl -n "$NS" logs "$pod" -c setup --tail=60 >&2 || true
				die "setup exited $init_exit"
			fi
		fi
		[ "$waited" -lt "$setup_timeout" ] || {
			[ -z "$pod" ] || kubectl -n "$NS" logs "$pod" -c setup --tail=60 >&2 || true
			die "setup not ready after ${setup_timeout}s"
		}
		sleep 5
		waited=$((waited + 5))
	done
	kubectl -n "$NS" logs "$pod" -c setup --tail=20 || true
	printf 'deploy-probe: %s is probing (id %s)\n' "$pod" "$id"
	printf '%s\n' "$id"
}

start() {
	launch
	[ -n "${LAUNCHED_ID:-}" ] || die "nothing is serving in $NS to probe"
	wait_ready
}

stop() {
	local id
	id="$(current_id)"
	if [ -n "${DEPLOY_PROBE_BROKEN:-}" ]; then
		# Launched and then broke, or never launched: its window is no
		# deploy's evidence. Make sure it cannot outlive this run.
		if [ -n "$id" ]; then
			kubectl -n "$NS" delete job "$(job_name "$id")" --ignore-not-found >/dev/null || true
			kubectl -n "$NS" delete configmap "$(job_name "$id")" --ignore-not-found >/dev/null || true
		fi
		die "$DEPLOY_PROBE_BROKEN"
	fi
	if [ -z "$id" ] && [ -n "${DEPLOY_PROBE_SKIPPED:-}" ]; then
		summary "### ➖ Deploy probe: skipped" "" "${DEPLOY_PROBE_SKIPPED}."
		printf 'deploy-probe: skipped: %s\n' "$DEPLOY_PROBE_SKIPPED"
		return 0
	fi
	[ -n "$id" ] || die "stop needs PROBE_ID (or DEPLOY_PROBE_ID from launch)"
	local job pod
	job="$(job_name "$id")"

	# The retire scales the old colour to 0, and its pod lives on for its
	# grace period. Stop now and the probe drains the slow download at full
	# speed, which can finish before that pod dies and hide the cut (#1585).
	# So wait for the pod to be gone, then a little longer.
	[ -z "${RETIRED_COLOUR:-}" ] || settle "$RETIRED_COLOUR"

	# The old name may have disappeared with the retired node (#1868). Resolve
	# the current pod only after the wait; a missing observation fails closed.
	pod="$(pod_of "$job")"
	[ -n "$pod" ] || die "no pod for $job after the retirement wait; the observation window cannot be collected"
	kubectl -n "$NS" exec "$pod" -c probe -- touch /work/stop || die "could not signal $pod"
	printf 'deploy-probe: stop sent to %s; waiting for the drain\n' "$pod"

	local waited=0 timeout="${STOP_TIMEOUT:-2400}" phase
	while :; do
		if ! phase="$(kubectl -n "$NS" get pod "$pod" -o jsonpath='{.status.phase}' 2>/dev/null)"; then
			die "probe pod $pod disappeared during the drain; its verdict is unavailable"
		fi
		case "$phase" in Succeeded | Failed) break ;; esac
		[ "$waited" -lt "$timeout" ] || die "probe still draining after ${timeout}s"
		sleep 10
		waited=$((waited + 10))
	done

	local logs file
	logs="$(kubectl -n "$NS" logs "$pod" -c probe)"
	kubectl -n "$NS" delete configmap "$job" --ignore-not-found >/dev/null || true
	file="$(mktemp "${RUNNER_TEMP:-/tmp}/deploy-probe-verdict.XXXXXX")"
	printf '%s\n' "$logs" | sed -n 's/^PROBE_VERDICT //p' | tail -n 1 >"$file"
	if [ ! -s "$file" ]; then
		printf '%s\n' "$logs" | tail -n 40 >&2
		die "the probe printed no verdict"
	fi
	# The verdict is in hand and the log is in this run's output, so the Job has
	# done its work. Delete it rather than leave it to its TTL: one probe Job
	# per deploy, kept for a day, filled ci's `count/jobs.batch` quota, and the
	# next deploy's own hook Jobs (er-db-bootstrap, the schema migration) were
	# refused (#1821). A probe with no verdict is kept for diagnosis instead.
	kubectl -n "$NS" delete job "$job" --ignore-not-found --wait=false >/dev/null || true
	if ! revoke_readonly_key "$file"; then
		printf '::warning::the read-only probe key could not be revoked; the verdict will fail\n' >&2
	fi

	# Which known gaps may excuse a failure: those whose ticket is still OPEN.
	# A lookup that fails excuses nothing.
	local open="" ticket state
	for ticket in $(node scripts/ci/deploy-probe.mjs known-tickets); do
		state="$(gh issue view "$ticket" -R "${GITHUB_REPOSITORY:-athvin/entity-resolution-engine}" --json state --jq .state 2>/dev/null || true)"
		case "$state" in
		OPEN) open="$open $ticket" ;;
		CLOSED) ;;
		*) printf '::warning::could not read the state of #%s, so its known gap excuses nothing\n' "$ticket" ;;
		esac
	done

	local rc=0
	PROBE_OPEN_TICKETS="$open" node scripts/ci/deploy-probe.mjs report "$file" || rc=$?
	printf 'deploy-probe: verdict kept at %s\n' "$file"
	if [ -n "${DEPLOY_PROBE_MARKS_MISSED:-}" ]; then
		# A missing mark shifts failures into the wrong phase, where a known
		# gap may excuse them or not. Either way the verdict is not one to trust.
		summary "" "**Marks not made:** ${DEPLOY_PROBE_MARKS_MISSED}. The verdict cannot place its failures in phases, so it is not trusted."
		printf 'deploy-probe: marks not made: %s\n' "$DEPLOY_PROBE_MARKS_MISSED" >&2
		[ "$rc" -ne 0 ] || rc=2
	fi
	if [ "${DEPLOY_ENV:-}" = prod ]; then
		if ! publish_verdict "$rc"; then
			summary "" "**Alarm publication failed:** the verdict could not be written to ER/Deploy CanaryFailures."
			[ "$rc" -ne 0 ] || rc=1
		fi
	fi
	return "$rc"
}

revoke_readonly_key() {
	local file="$1" key_id org role colour
	read -r key_id org role < <(node -e '
		const v = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
		console.log(`${v.keyId ?? ""} ${v.org ?? ""} ${v.keyRole ?? "admin"}`);' "$file")
	[ "$role" = viewer ] || return 0
	[ -n "$key_id" ] && [ -n "$org" ] || return 1
	colour="$(kubectl -n "$NS" get svc er-web -o jsonpath='{.spec.selector.er\.dupezero\.com/color}' 2>/dev/null || true)"
	[ -n "$colour" ] || return 1
	kubectl -n "$NS" exec "deploy/web-api-$colour" -c er-web -- node -e '
		const [org, keyId] = process.argv.slice(1);
		fetch(`http://localhost:8000/v1/orgs/${org}/api-keys/${keyId}`, {
			method: "DELETE",
			headers: { Authorization: `Bearer ${process.env.ERSERVER_OPERATOR_TOKEN}` },
		}).then((r) => {
			console.log(`read-only probe key revocation: ${r.status}`);
			process.exit(r.ok ? 0 : 1);
		}).catch((error) => { console.error(error); process.exit(1); });' "$org" "$key_id" || return 1
	node -e '
		const fs = require("fs");
		const file = process.argv[1];
		const verdict = JSON.parse(fs.readFileSync(file, "utf8"));
		verdict.keyRevoked = true;
		fs.writeFileSync(file, JSON.stringify(verdict, null, 2));' "$file"
}

# Wait until the retired colour has no pods, then SETTLE_SECONDS more. Bounded:
# a pod stuck terminating must not hold the verdict forever, and the verdict
# still runs after the bound.
settle() {
	local colour="$1" waited=0 sel
	sel="app.kubernetes.io/name=web-api,app.kubernetes.io/instance=er-platform,er.dupezero.com/color=$colour"
	while [ -n "$(kubectl -n "$NS" get pods -l "$sel" -o name 2>/dev/null || true)" ]; do
		if [ "$waited" -ge 300 ]; then
			printf 'deploy-probe: %s pods still present after 300s; stopping the probe anyway\n' "$colour"
			break
		fi
		sleep 5
		waited=$((waited + 5))
	done
	printf 'deploy-probe: %s retired (%ss); settling %ss\n' "$colour" "$waited" "${SETTLE_SECONDS:-30}"
	sleep "${SETTLE_SECONDS:-30}"
}

# Tell the probe a deploy phase started, so the verdict can place each failure
# in its phase and knows the flip happened even when both colours run the same
# web build. The name is the only input and is restricted to [a-z0-9-].
mark() {
	local name="${1:-}"
	case "$name" in '' | *[!a-z0-9-]*) die "mark needs a name matching [a-z0-9-]+" ;; esac
	# Nothing was launched on purpose (a first install), or the probe is
	# already recorded as broken: there is no window to mark.
	[ -z "${DEPLOY_PROBE_BROKEN:-}" ] || return 0
	local id
	id="$(current_id)"
	if [ -z "$id" ]; then
		[ -z "${DEPLOY_PROBE_SKIPPED:-}" ] || return 0
		die "mark needs PROBE_ID (or DEPLOY_PROBE_ID from launch)"
	fi
	local pod line
	pod="$(pod_of "$(job_name "$id")")"
	[ -n "$pod" ] || die "no probe pod for $id"
	if [ "${ASSISTANT_STREAM:-off}" = on ]; then
		case "$name" in
		flip | flip-back | flip-restored)
			# Arm first, then wait for the open SSE response before recording the
			# selector's flip mark. The response therefore predates the flip.
			local arm_index waited=0
			# shellcheck disable=SC2016 # node, not the shell, expands this
			arm_index="$(kubectl -n "$NS" exec "$pod" -c probe -- node -e '
				const fs = require("fs");
				const file = "/work/marks";
				const count = fs.existsSync(file) ? fs.readFileSync(file, "utf8").split("\n").filter((l) => l.trim()).length : 0;
				fs.appendFileSync(file, `${new Date().toISOString()} assistant-arm\n`);
				process.stdout.write(String(count + 1));')" || die "could not arm the assistant for $name"
			while ! kubectl -n "$NS" exec "$pod" -c probe -- test -f "/work/assistant-ready-$arm_index" >/dev/null 2>&1; do
				[ "$waited" -lt "${ASSISTANT_OPEN_TIMEOUT:-45}" ] || die "assistant did not open for $name"
				sleep 1
				waited=$((waited + 1))
			done
			;;
		esac
	fi
	# Stamped by the POD's clock, to the millisecond: the clock every failure's
	# time comes from, so a failure a second either side of the mark lands in
	# the right phase whatever the runner's clock says.
	# shellcheck disable=SC2016 # node, not the shell, expands this
	line="$(kubectl -n "$NS" exec "$pod" -c probe -- node -e '
		const l = `${new Date().toISOString()} ${process.argv[1]}\n`;
		require("fs").appendFileSync("/work/marks", l);
		process.stdout.write(l);' "$name")" || die "could not mark $name on $pod"
	printf 'deploy-probe: marked %s\n' "$line"
}

# DEPLOY_PROBE_SOFT=1: run launch, wait or mark as a child and never fail.
# A failed launch or wait is recorded as DEPLOY_PROBE_BROKEN, a failed mark in
# DEPLOY_PROBE_MARKS_MISSED, both for `stop` (see the header).
soft() {
	local rc=0 why die_file
	die_file="$(mktemp "${RUNNER_TEMP:-/tmp}/deploy-probe-die.XXXXXX")"
	DEPLOY_PROBE_SOFT='' DEPLOY_PROBE_DIE_FILE="$die_file" bash "$SELF" "$@" || rc=$?
	if [ "$rc" -ne 0 ]; then
		why="$(head -n 1 "$die_file" 2>/dev/null || true)"
		why="$*: ${why:-exited $rc}"
		printf '::warning::deploy probe %s. The deploy goes on; the verdict step will fail.\n' "$why"
		if [ "$1" = mark ]; then
			env_out DEPLOY_PROBE_MARKS_MISSED "${DEPLOY_PROBE_MARKS_MISSED:+$DEPLOY_PROBE_MARKS_MISSED }${2:-?}"
		else
			env_out DEPLOY_PROBE_BROKEN "$why"
		fi
	fi
	rm -f "$die_file"
}

render_job() {
	local job="$1" image="$2" deadline="$3" origin="$4"
	# BYO (dev `ci`): the org's lake and config live on the shared volume, so
	# SETUP — and only setup — mounts it to create them. The probe container
	# never sees the volume. `auto` needs neither.
	local mode="${CANARY_MODE:-byo}" efs_volume="" efs_mount=""
	case "$mode" in
	byo)
		efs_volume="        - { name: efs, persistentVolumeClaim: { claimName: er-efs } }"
		efs_mount="            - { name: efs, mountPath: /srv/er }"
		;;
	auto) ;;
	*) die "CANARY_MODE must be byo or auto, not '$mode'" ;;
	esac
	cat <<EOF
apiVersion: batch/v1
kind: Job
metadata:
  name: $job
  labels:
    app.kubernetes.io/name: er-deploy-probe
    app.kubernetes.io/part-of: er
    # github-actions = launched by deploy.yml, so a later deploy may treat it
    # as an orphan (see launch); manual = started by hand, never touched.
    er.dupezero.com/probe-origin: $origin
spec:
  backoffLimit: 0
  activeDeadlineSeconds: $deadline
  # A backstop only: stop() deletes the Job once its verdict is read. This
  # catches the probes whose deploy never reached stop(). A day's TTL here
  # filled ci's 30-Job quota and failed the deploys' own hook Jobs (#1821).
  # (No backticks in this comment: it is inside an unquoted heredoc.)
  ttlSecondsAfterFinished: 3600
  template:
    metadata:
      # This Job is the measurement window. Karpenter consolidation removed it
      # before the forced events (#2102); its bounded lifetime releases the node.
      annotations:
        karpenter.sh/do-not-disrupt: "true"
      labels:
        app.kubernetes.io/name: er-deploy-probe
    spec:
      restartPolicy: Never
      automountServiceAccountToken: false
      securityContext:
        runAsNonRoot: true
        runAsUser: 1000
        runAsGroup: 1000
        seccompProfile:
          type: RuntimeDefault
      volumes:
        - name: probe
          configMap:
            name: $job
        - name: work
          emptyDir:
            sizeLimit: 64Mi
${efs_volume}
      initContainers:
        - name: setup
          image: $image
          command: ["node", "/probe/deploy-probe.mjs", "setup"]
          env:
            - name: OPERATOR_TOKEN
              valueFrom:
                secretKeyRef:
                  name: er-erserver-env
                  key: ERSERVER_OPERATOR_TOKEN
            - { name: API_URL, value: "http://er-api:8000" }
            - { name: CANARY_ORG, value: "deploy-canary" }
            - { name: BULK_ROWS, value: "${BULK_ROWS:-100000}" }
            - { name: SETUP_SECONDS, value: "${SETUP_TIMEOUT:-3600}" }
            - { name: FIXTURE_DIR, value: "/probe" }
            - { name: WORK_DIR, value: "/work" }
            - { name: CANARY_MODE, value: "$mode" }
            - { name: PROBE_KEY_ROLE, value: "${PROBE_KEY_ROLE:-admin}" }
            - { name: ASSISTANT_STREAM, value: "${ASSISTANT_STREAM:-off}" }
            - { name: CANARY_BYO_ROOT, value: "/srv/er" }
          resources:
            requests: { cpu: 100m, memory: 256Mi }
            limits: { cpu: "1", memory: 512Mi }
          securityContext: &hardened
            allowPrivilegeEscalation: false
            readOnlyRootFilesystem: true
            capabilities:
              drop: ["ALL"]
          volumeMounts:
            - { name: probe, mountPath: /probe, readOnly: true }
            - { name: work, mountPath: /work }
${efs_mount}
      containers:
        - name: probe
          image: $image
          command: ["node", "/probe/deploy-probe.mjs", "run"]
          env:
            - { name: WEB_URL, value: "${WEB_URL:-http://er-web:3000}" }
            - { name: API_URL, value: "${API_URL:-http://er-api:8000}" }
            - { name: INTERNAL_API_URL, value: "http://er-api:8000" }
            - { name: CUSTOMER_API_URL, value: "${CUSTOMER_API_URL:-http://er-customer-api:8001}" }
            - { name: WORK_DIR, value: "/work" }
            - { name: CHECK_CUSTOMER_API, value: "${CHECK_CUSTOMER_API:-0}" }
            - { name: MAX_SECONDS, value: "${MAX_SECONDS:-5400}" }
            - { name: STREAM_SECONDS, value: "${STREAM_SECONDS:-1200}" }
            - { name: RUNS, value: "${RUNS:-on}" }
            - { name: ASSISTANT_STREAM, value: "${ASSISTANT_STREAM:-off}" }
            - { name: EXPECT_FLIPBACK, value: "${EXPECT_FLIPBACK:-0}" }
          resources:
            requests: { cpu: 100m, memory: 128Mi }
            limits: { cpu: "1", memory: 256Mi }
          securityContext: *hardened
          volumeMounts:
            - { name: probe, mountPath: /probe, readOnly: true }
            - { name: work, mountPath: /work }
EOF
}

if [ "${DEPLOY_PROBE_SOFT:-}" = 1 ]; then
	case "$CMD" in launch | wait | mark)
		soft "$@"
		exit 0
		;;
	esac
fi
command -v kubectl >/dev/null || die "kubectl is not on PATH"

case "$CMD" in
start) start ;;
launch) launch ;;
wait) wait_ready ;;
mark) mark "${2:-}" ;;
stop) stop ;;
*) die "usage: deploy-probe.sh start | launch | wait | mark <phase> | stop" ;;
esac
