#!/usr/bin/env bash
# Run the deploy probe (scripts/ci/deploy-probe.mjs, #1577) as an in-cluster
# Job around a blue/green deploy, and report its verdict.
#
#   bash scripts/ci/deploy-probe.sh start         # before the deploy touches anything
#   bash scripts/ci/deploy-probe.sh mark <phase>  # at each phase; `flip` is special
#   … deploy inactive colour, smoke, cut over, retire …
#   bash scripts/ci/deploy-probe.sh stop          # after the retire
#
# MARKS. Each failure in the verdict is placed in the phase it happened in, and
# a `flip` mark is what lets the verdict count the cutover as crossed when both
# colours serve the same web build (a backend-only release reuses the er-web
# image, so the page's build id cannot tell the colours apart).
#
# WHY A JOB IN THE NAMESPACE. Every probe request must open a NEW connection
# to the Service so it is routed afresh — the property `kubectl port-forward`
# cannot give (it binds one pod and stays there, which is why the old
# acceptance loop never crossed a flip). A pod beside the app reaches the same
# ClusterIPs the ingress does.
#
# TWO CONTAINERS, TWO CREDENTIALS. The init container `setup` is the only place
# the operator token is mounted: it ensures the canary org (`deploy-canary`), seeds
# it through the tenant-public API, and mints a short-lived admin key into an
# emptyDir. The `probe` container holds only that key, and revokes it at the
# end. No ServiceAccount token is mounted in either.
#
# Inputs (env):
#   CI_NAMESPACE     namespace to probe (default `ci`)
#   PROBE_ID         names the Job; `start` prints it and appends it to
#                    $GITHUB_ENV as DEPLOY_PROBE_ID; `stop` reads either
#   PROBE_IMAGE      image to run node in (default: the live colour's er-web)
#   BULK_ROWS        synthetic rows behind the slow export (default 100000;
#                    seeded once per namespace, 0 disables the stream check)
#   RUNS             on|off — back-to-back runs during the window (default on)
#   CANARY_MODE      byo|auto — how the canary org is made (default byo, which
#                    is dev `ci`: no ER_PROVISION_MODE there, so the org carries
#                    a file-backed lake on the `er-efs` volume, and setup alone
#                    mounts that volume to create it); auto when the server
#                    provisions from its deployment profile
#   MAX_SECONDS      hard stop for the probe loop (default 5400)
#   SETUP_TIMEOUT    seconds to wait for setup (default 3600: the FIRST setup
#                    in a namespace resolves the bulk corpus; later ones reuse it)
#   STOP_TIMEOUT     seconds to wait for the drain after `stop` (default 2400)
# Exit: 0 pass · 1 failures · 3 inconclusive (flip not observed) · 2 could not run
set -euo pipefail

cd "$(cd "$(dirname "$0")/../.." && pwd)"

NS="${CI_NAMESPACE:-ci}"
CMD="${1:-}"
die() {
	printf 'deploy-probe: %s\n' "$1" >&2
	exit 2
}
command -v kubectl >/dev/null || die "kubectl is not on PATH"

job_name() { printf 'er-deploy-probe-%s' "$1"; }
pod_of() {
	kubectl -n "$NS" get pods -l "job-name=$1" -o jsonpath='{.items[0].metadata.name}' 2>/dev/null || true
}

start() {
	command -v node >/dev/null || die "node is not on PATH"
	# The detector's own test first: a probe that cannot see a page's assets or
	# build id would report a clean deploy it never measured.
	node --test scripts/ci/deploy-probe.test.mjs >/dev/null || die "deploy-probe.test.mjs failed; not launching a probe that cannot see"

	local id="${PROBE_ID:-$(date -u +%Y%m%d%H%M%S)}"
	local job
	job="$(job_name "$id")"
	local image="${PROBE_IMAGE:-}"
	if [ -z "$image" ]; then
		local live
		live="$(kubectl -n "$NS" get svc er-web -o jsonpath='{.spec.selector.er\.dupezero\.com/color}')"
		[ -n "$live" ] || die "cannot read the live colour from svc/er-web"
		image="$(kubectl -n "$NS" get "deploy/web-api-$live" -o jsonpath='{.spec.template.spec.containers[?(@.name=="er-web")].image}')"
	fi
	[ -n "$image" ] || die "no image to run the probe in"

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
	render_job "$job" "$image" "$deadline" | kubectl -n "$NS" apply -f - >/dev/null
	printf 'deploy-probe: started %s (image %s)\n' "$job" "$image"
	[ -z "${GITHUB_ENV:-}" ] || printf 'DEPLOY_PROBE_ID=%s\n' "$id" >>"$GITHUB_ENV"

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

stop() {
	local id="${PROBE_ID:-${DEPLOY_PROBE_ID:-}}"
	[ -n "$id" ] || die "stop needs PROBE_ID (or DEPLOY_PROBE_ID from start)"
	local job pod
	job="$(job_name "$id")"
	pod="$(pod_of "$job")"
	[ -n "$pod" ] || die "no pod for $job"
	kubectl -n "$NS" exec "$pod" -c probe -- touch /work/stop || die "could not signal $pod"
	printf 'deploy-probe: stop sent to %s; waiting for the drain\n' "$pod"

	local waited=0 timeout="${STOP_TIMEOUT:-2400}" phase
	while :; do
		phase="$(kubectl -n "$NS" get pod "$pod" -o jsonpath='{.status.phase}' 2>/dev/null || true)"
		case "$phase" in Succeeded | Failed) break ;; esac
		[ "$waited" -lt "$timeout" ] || die "probe still draining after ${timeout}s"
		sleep 10
		waited=$((waited + 10))
	done

	local logs verdict
	logs="$(kubectl -n "$NS" logs "$pod" -c probe)"
	verdict="$(printf '%s\n' "$logs" | sed -n 's/^PROBE_VERDICT //p' | tail -n 1)"
	kubectl -n "$NS" delete configmap "$job" --ignore-not-found >/dev/null || true
	if [ -z "$verdict" ]; then
		printf '%s\n' "$logs" | tail -n 40 >&2
		die "the probe printed no verdict"
	fi
	node scripts/ci/deploy-probe.mjs report "$verdict"
}

# Tell the probe a deploy phase started, so the verdict can place each failure
# in its phase and knows the flip happened even when both colours run the same
# web build. The name is the only input and is restricted to [a-z0-9-].
mark() {
	local name="${1:-}"
	case "$name" in '' | *[!a-z0-9-]*) die "mark needs a name matching [a-z0-9-]+" ;; esac
	local id="${PROBE_ID:-${DEPLOY_PROBE_ID:-}}"
	[ -n "$id" ] || die "mark needs PROBE_ID (or DEPLOY_PROBE_ID from start)"
	local pod
	pod="$(pod_of "$(job_name "$id")")"
	[ -n "$pod" ] || die "no probe pod for $id"
	local t
	t="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
	kubectl -n "$NS" exec "$pod" -c probe -- sh -c 'printf "%s %s\n" "$1" "$2" >>/work/marks' mark "$t" "$name" ||
		die "could not mark $name on $pod"
	printf 'deploy-probe: marked %s at %s\n' "$name" "$t"
}

render_job() {
	local job="$1" image="$2" deadline="$3"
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
spec:
  backoffLimit: 0
  activeDeadlineSeconds: $deadline
  ttlSecondsAfterFinished: 86400
  template:
    metadata:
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
            - { name: WEB_URL, value: "http://er-web:3000" }
            - { name: API_URL, value: "http://er-api:8000" }
            - { name: WORK_DIR, value: "/work" }
            - { name: MAX_SECONDS, value: "${MAX_SECONDS:-5400}" }
            - { name: STREAM_SECONDS, value: "${STREAM_SECONDS:-1200}" }
            - { name: RUNS, value: "${RUNS:-on}" }
          resources:
            requests: { cpu: 100m, memory: 128Mi }
            limits: { cpu: "1", memory: 256Mi }
          securityContext: *hardened
          volumeMounts:
            - { name: probe, mountPath: /probe, readOnly: true }
            - { name: work, mountPath: /work }
EOF
}

case "$CMD" in
start) start ;;
mark) mark "${2:-}" ;;
stop) stop ;;
*) die "usage: deploy-probe.sh start | mark <phase> | stop" ;;
esac
