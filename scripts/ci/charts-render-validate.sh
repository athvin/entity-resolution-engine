#!/usr/bin/env bash
# infra.yml's chart job: render every profile and schema-validate it.
#
# One render per manifest set, because a template guarded by `if` is unchecked
# in the profiles that disable it: the default dev profile, the kind profile
# (`web.enabled: false`, so no BFF container and no drizzle hook), the kind
# full-stack overlay (the provisioning env and er-api's NodePort), and the
# namespace chart.
#
# `-ignore-missing-schemas` is needed for the ExternalSecret CRD, which has no
# published schema. It is a real gap — a typo in a CRD's `kind` would be
# skipped rather than caught — which is why this prints the skipped count
# rather than hiding it, and why the selector gate (charts-check.py) checks
# relationships no schema could express anyway.
set -euo pipefail
render() {
  echo "== $1 =="
  shift
  helm template "$@" > /tmp/render.yaml
  kubeconform -strict -summary -ignore-missing-schemas \
    -kubernetes-version 1.32.0 /tmp/render.yaml
}
render "er-platform (dev profile)" er-platform infra/k8s/charts/er-platform \
  --namespace ci --set developer=ci \
  --set efs.fileSystemId=fs-0 --set efs.accessPointId=fsap-0 \
  --set ingress.enabled=true \
  --set 'ingress.certificateArn=arn:aws:acm:us-east-2:0:certificate/0'
# The ci release's overlay (#1722): the provisioning profile deploy.yml's dev
# leg layers in, rendered as dev renders it.
render "er-platform (ci profile)" er-platform infra/k8s/charts/er-platform \
  --namespace ci --set developer=ci -f infra/k8s/charts/er-platform/values-ci.yaml \
  --set efs.fileSystemId=fs-0 --set efs.accessPointId=fsap-0
render "er-platform (staged workspace assets)" er-platform infra/k8s/charts/er-platform \
  --namespace ci --set efs.fileSystemId=fs-0 --set efs.accessPointId=fsap-0 \
  --set color.green.browserApp=true --set efs.browserAssetsAccessPointId=fsap-browser
render "er-platform (kind profile)" er-platform infra/k8s/charts/er-platform \
  --namespace er -f infra/k8s/charts/er-platform/values-kind.yaml
# The frontend full-stack tier's overlay (#1761): the only render where the
# provisioning profile's env and er-api's NodePort exist at all.
render "er-platform (kind full-stack profile)" er-platform infra/k8s/charts/er-platform \
  --namespace er-kind -f infra/k8s/charts/er-platform/values-kind.yaml \
  -f infra/k8s/charts/er-platform/values-kind-fullstack.yaml
render "er-dev-namespace" ci infra/k8s/charts/er-dev-namespace \
  --namespace default --set developer=ci \
  --set webIngressFromVpc.enabled=true

# Platform-owned boundary for a separate product; no missing-schema allowance.
kubeconform -strict -summary -kubernetes-version 1.32.0 infra/k8s/duckfleet/dev/bootstrap.yaml
python3 scripts/ci/duckfleet-boundary-test.py

render "er-duckfleet-dataset" dataset-boundary infra/k8s/charts/er-duckfleet-dataset \
  --namespace default --set orgId=org-a --set datasetId=dataset-a --set clientNamespace=er
python3 scripts/ci/duckfleet-dataset-test.py
