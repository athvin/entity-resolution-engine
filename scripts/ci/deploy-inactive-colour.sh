#!/usr/bin/env bash
# Phase 1 of the blue/green cutover: deploy the INACTIVE colour (deploy.yml).
#
# Traffic does NOT move here: `color.active` stays on the live colour, and the
# new digests go into the other one. THE SCHEMA GATE IS THE HOOK, not a step:
# `er-schema-migrate` (weight -5) runs `er-server migrate --expect-additive`,
# which plans first and refuses — writing nothing — if the release is
# breaking. Helm runs hooks before any release object is applied, so a
# breaking release fails with the live colour untouched.
#
# `images.migrator.digest` is the candidate for every schema hook. The shared
# `images.api.digest` remains the LIVE colour for the dispatcher, task template
# and CronJobs; only the inactive colour's per-colour pins receive the candidate.
#
# PLATFORM_VALUES supplies the environment's static Helm values. Production
# discovers its web, customer and browser target group ARNs by name and passes
# them to each Helm upgrade so the bindings survive the colour change.
#
# Inputs (env): CI_NAMESPACE, LIVE, TARGET, FIRST, LIVE_MANIFEST,
# NEW_API, NEW_WEB, NEW_WORKSPACE_ASSETS, FS, AP, BROWSER_AP, MIGRATION_HELM_TIMEOUT_MINUTES.
# WEB_REPLICAS defaults to 2; the capacity-constrained dev deploy sets it to 1.
set -euo pipefail

# §3.5's refusal, at the boundary where it cannot be bypassed: a deploy passes
# a DIGEST, and anything else — a tag, a bare repository, an empty string —
# stops the release here rather than pulling something mutable. The resolve
# step only ever emits digests, so a failure here means the inputs were
# hand-fed or the resolver was bypassed, both of which must fail loudly.
for digest in "$NEW_API" "$NEW_WEB" "$NEW_WORKSPACE_ASSETS"; do
	case "$digest" in
	sha256:*) ;;
	*)
		echo "::error::refusing to deploy '$digest' — §14.2 deploys reference an image by sha256 digest, never a tag"
		exit 1
		;;
	esac
done

retained="$(bash scripts/ci/deploy-preflight-images.sh)"
args=(
	--namespace "$CI_NAMESPACE" --set "developer=$CI_NAMESPACE"
	--set "images.migrator.digest=$NEW_API"
	--set "images.web.digest=$NEW_WEB"
	--set "efs.fileSystemId=$FS"
	--set "efs.accessPointId=$AP"
	--set "efs.browserAssetsAccessPointId=${BROWSER_AP:?browser release access point is required}"
	--set "color.active=$LIVE"
	--set "color.$TARGET.replicas=${WEB_REPLICAS:-2}"
	--set "color.$TARGET.customerApi=true"
	--set "color.$TARGET.browserApp=true"
	--set "color.$TARGET.api.digest=$NEW_API"
	--set "color.$TARGET.web.digest=$NEW_WEB"
	--set "color.$TARGET.workspaceAssets.digest=$NEW_WORKSPACE_ASSETS"
)
if [ -n "$retained" ]; then
	args+=(--set "executor.retainedDigests={$retained}")
else
	args+=(--set-json "executor.retainedDigests=[]")
fi
if [ -n "${PLATFORM_VALUES:-}" ]; then
	args+=(-f "$PLATFORM_VALUES")
fi
# The cost roll-up CronJob (#667) runs only where its IAM exists: the dev
# `ci` namespace's er-api Pod Identity role (infra/terraform/envs/dev/cost-roll.tf).
if [ "${COST_ROLL:-}" = "true" ]; then
	args+=(--set "costRoll.enabled=true")
fi
if [ -n "${TARGET_GROUP_ARN:-}" ]; then
	args+=(--set "edge.targetGroupArn=$TARGET_GROUP_ARN")
fi
if [ -n "${CUSTOMER_TARGET_GROUP_ARN:-}" ]; then
	args+=(--set "edge.customerTargetGroupArn=$CUSTOMER_TARGET_GROUP_ARN")
fi
if [ -n "${BROWSER_TARGET_GROUP_ARN:-}" ]; then
	args+=(--set "edge.browserTargetGroupArn=$BROWSER_TARGET_GROUP_ARN")
fi
if [ "$FIRST" = "true" ]; then
	args+=(--set "images.api.digest=$NEW_API")
else
	# Candidate hooks use the migrator; live pipeline components stay on old code.
	args+=(
		--set "images.api.digest=${LIVE_API:?the active API digest is required}"
		--set "color.$LIVE.customerApi=${LIVE_CUSTOMER:-false}"
		--set "color.$LIVE.browserApp=${LIVE_BROWSER:-false}"
		--set-file "color.$LIVE.frozenManifest=${LIVE_MANIFEST:?set the installed live Deployment}"
	)
fi
helm upgrade --install er-platform infra/k8s/charts/er-platform \
	"${args[@]}" --atomic --wait --timeout "${MIGRATION_HELM_TIMEOUT_MINUTES:?set the migration Helm timeout}m"
kubectl -n "$CI_NAMESPACE" rollout status "deploy/web-api-$TARGET" --timeout=5m
EXPECTED_IMAGE="$NEW_API" bash scripts/ci/deploy-candidate-image.sh

asset_image="$(kubectl -n "$CI_NAMESPACE" get "deploy/web-api-$TARGET" \
	-o 'jsonpath={.spec.template.spec.initContainers[?(@.name=="workspace-assets")].image}')"
if [[ "$asset_image" != */er-workspace-assets@"$NEW_WORKSPACE_ASSETS" ]]; then
	echo "::error::the candidate is missing the selected workspace asset image digest"
	exit 1
fi
echo "The candidate workspace assets use $asset_image"
