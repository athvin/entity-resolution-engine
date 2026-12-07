#!/usr/bin/env bash
# Stage the self-serve provisioning profile's files onto an environment's EFS
# (#1722): the starter configs ER_PROVISION_CONFIG_TEMPLATE_{PERSON,ACCOUNT}
# name, and the engine seed directory ER_PROVISION_ENGINE_SEED_DIR names.
#
#   NS=ci   bash scripts/ci/provision-stage.sh    # dev (er-dev's ci namespace)
#   NS=app  bash scripts/ci/provision-stage.sh    # prod (er-prod's app namespace)
#
# The current kubectl context picks the cluster (deploy.yml has already run
# `aws eks update-kubeconfig`); by hand, pass KUBE_CONTEXT=er-dev or er-prod.
#
# What lands, under the chart's efs.mountPath (/srv/er):
#   provision/starters/person.yaml, account.yaml  — copied into a new org as its config v1
#   provision/engine/*                             — copied into each new org's
#                                                    tenants/<org>/_engine/ (#1827)
# These are SEEDS, never written by a tenant: provisioning copies them, and a
# tenant's `train` appends to its own copy. So restaging overwrites them, and an
# org that already exists keeps the copy it was provisioned with.
#
# The files are the same committed fixtures the kind full-stack tier stages
# (scripts/frontend-dev/fullstack-kind.sh) and the founder e2e proves.
#
# Mechanism: a ConfigMap of the files (~0.5 MiB, under the 1 MiB limit) and a
# bare Pod — not a Job, so it takes no `count/jobs.batch` quota (#1821) — that
# mounts the er-efs claim and copies them in. The Pod runs the live colour's
# er-web image, as the deploy probe does, so no other image is pulled.
set -euo pipefail

NS="${NS:?NS (the namespace: ci or app) is required}"
CTX=()
[ -z "${KUBE_CONTEXT:-}" ] || CTX=(--context "$KUBE_CONTEXT")
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
NAME=er-provision-stage
MOUNT=/srv/er

die() {
	printf 'provision-stage: %s\n' "$1" >&2
	exit 1
}
k() { kubectl "${CTX[@]}" -n "$NS" "$@"; }

cleanup() {
	k delete pod "$NAME" --ignore-not-found --wait=false >/dev/null 2>&1 || true
	k delete configmap "$NAME" --ignore-not-found >/dev/null 2>&1 || true
}
trap cleanup EXIT

live="$(k get svc er-web -o jsonpath='{.spec.selector.er\.dupezero\.com/color}')"
[ -n "$live" ] || die "nothing serves in $NS yet, so there is no image to stage with"
image="$(k get "deploy/web-api-$live" -o jsonpath='{.spec.template.spec.containers[?(@.name=="er-web")].image}')"
[ -n "$image" ] || die "no er-web image on web-api-$live"

cleanup
k create configmap "$NAME" \
	--from-file=person.yaml="$REPO_ROOT/rust/crates/er-cli/tests/fixtures/test.yaml" \
	--from-file=account.yaml="$REPO_ROOT/fixtures/static/acct_10/config.yaml" \
	--from-file=model_test_v1.json="$REPO_ROOT/fixtures/static/model_test_v1.json" \
	--from-file=model_test_v1.tf.csv="$REPO_ROOT/fixtures/static/model_test_v1.tf.csv" \
	--from-file=acct_model_v1.json="$REPO_ROOT/fixtures/static/acct_model_v1.json" \
	--from-file=acct_model_v1.tf.csv="$REPO_ROOT/fixtures/static/acct_model_v1.tf.csv" \
	--from-file=nickname_variants.csv="$REPO_ROOT/rust/crates/er-cli/tests/fixtures/nickname_variants.csv" \
	>/dev/null

# The access point fixes the uid on EFS (1001, the er uid); the Pod matches it.
k apply -f - >/dev/null <<EOF
apiVersion: v1
kind: Pod
metadata:
  name: $NAME
  labels: { app.kubernetes.io/name: $NAME, app.kubernetes.io/part-of: er }
spec:
  restartPolicy: Never
  automountServiceAccountToken: false
  securityContext:
    runAsNonRoot: true
    runAsUser: 1001
    runAsGroup: 1001
    seccompProfile: { type: RuntimeDefault }
  volumes:
    - { name: files, configMap: { name: $NAME } }
    - { name: efs, persistentVolumeClaim: { claimName: er-efs } }
  containers:
    - name: stage
      image: $image
      resources:
        requests: { cpu: 50m, memory: 64Mi, ephemeral-storage: 64Mi }
        limits: { cpu: 200m, memory: 128Mi }
      securityContext:
        allowPrivilegeEscalation: false
        capabilities: { drop: [ALL] }
      volumeMounts:
        - { name: files, mountPath: /files, readOnly: true }
        - { name: efs, mountPath: $MOUNT }
      command: [sh, -ec]
      args:
        - |
          mkdir -p $MOUNT/provision/starters $MOUNT/provision/engine $MOUNT/tenants
          cp /files/person.yaml /files/account.yaml $MOUNT/provision/starters/
          for f in model_test_v1.json model_test_v1.tf.csv acct_model_v1.json acct_model_v1.tf.csv nickname_variants.csv; do
            cp "/files/\$f" $MOUNT/provision/engine/
          done
          ls -l $MOUNT/provision/starters $MOUNT/provision/engine
EOF

k wait --for=jsonpath='{.status.phase}'=Succeeded "pod/$NAME" --timeout=300s >/dev/null ||
	{ k logs "$NAME" >&2 || true; die "the staging pod did not succeed"; }
k logs "$NAME"
printf 'provision-stage: staged the provisioning seeds into %s:%s/provision\n' "$NS" "$MOUNT"
