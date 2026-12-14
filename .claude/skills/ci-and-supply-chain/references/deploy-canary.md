# Production blue/green canary

The production deploy starts `scripts/ci/deploy-probe.sh launch` and waits for
setup before the inactive-colour phase. Setup uses the internal API to seed the
canary and create its export, then revokes its admin key. The probe holds only a
viewer key and opens fresh connections through `https://dupezero.com` and
`https://api.dupezero.com`, checking pages, static assets, health, PostgreSQL and
lake reads, and one slow export. Production does not submit resolution runs;
the development probe does that with its admin key.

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
export CANARY_MODE=auto PROBE_KEY_ROLE=viewer RUNS=off CHECK_CUSTOMER_API=1
export WEB_URL=https://dupezero.com API_URL=https://api.dupezero.com
export CUSTOMER_API_URL=https://api.dupezero.com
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
