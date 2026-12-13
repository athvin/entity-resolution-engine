# Production blue/green canary

The production deploy starts `scripts/ci/deploy-probe.sh launch` and waits for
setup before the inactive-colour phase. The probe opens a fresh connection for
every request through the live web and API Services. It checks pages and their
static assets, health, PostgreSQL and lake reads, small resolution runs, and one
slow export. The public edge probes use `https://dupezero.com/api/healthz` and
`https://api.dupezero.com/v1/orgs/deploy-probe/usage`.

`deploy-cutover.py` records `flip` when the selector moves. `deploy-probe.sh
stop` waits for the retired colour's pods to disappear, settles, drains the
export and runs, revokes the canary key, and writes the verdict to the deploy
summary. A passing verdict has zero failures and observed the flip. Failed and
inconclusive verdicts fail the deploy. Missing phase marks make the verdict
untrusted.

The same verdict publishes `ER/Deploy` `CanaryFailures`: 0 for a pass, 1 for a
failure or inconclusive result. `er-prod-deploy-canary-failures` pages the
production alert topic on 1 and clears on the next passing verdict. The deploy
role is the only identity that writes this metric; the probe pod has no AWS
identity. An IA log group cannot provide the metric filter this alarm would
otherwise need, so publication happens in `deploy-probe.sh stop` instead.

## Read or run the canary

The deploy run's **Deploy probe verdict** step is the first place to read the
counts, failure groups, runs and export outcome. For a manual run:

```sh
export CI_NAMESPACE=app CLUSTER=er-prod AWS_REGION=us-east-2 DEPLOY_ENV=prod
bash scripts/ci/deploy-probe.sh start
# Export the id printed by start before stopping in another shell.
export PROBE_ID=<probe-id>
bash scripts/ci/deploy-probe.sh stop
```

The stop step can take several minutes because it deliberately lets the export
cross retirement. Do not delete the probe Job before its verdict is read.

## Flip back

First identify the currently serving and previous colours with
`bash scripts/ci/deploy-read-colour.sh`. Restore the previous colour with the
same image, target-group, EFS and public-probe environment used by the deploy,
then run `bash scripts/ci/deploy-cutover.sh` with `LIVE` set to the current
colour and `TARGET` to the previous one. The cutover verifies the preview and
public edges before retirement. Keep the previous colour's pods available
until the public probes and canary are green.

If a failed deploy already restored the old colour, its verdict includes a
`flip-back` mark. Treat that as recovery evidence and diagnose the failed phase
before attempting another cutover.
