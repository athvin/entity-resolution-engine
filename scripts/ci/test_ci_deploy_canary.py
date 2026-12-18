import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]


class DeployCanaryContract(unittest.TestCase):
    def test_prod_verdict_publishes_pass_and_failure(self):
        probe = (ROOT / "scripts/ci/deploy-probe.sh").read_text()
        self.assertIn('if [ "${DEPLOY_ENV:-}" = prod ]', probe)
        self.assertIn("cloudwatch put-metric-data", probe)
        self.assertIn("--namespace ER/Deploy", probe)
        self.assertIn("MetricName=CanaryFailures", probe)
        self.assertIn("publish_verdict", probe)

    def test_failed_verdict_pages_the_prod_alert_topic(self):
        alarms = (ROOT / "infra/terraform/envs/prod/alarms-edge.tf").read_text()
        self.assertIn('resource "aws_cloudwatch_metric_alarm" "deploy_canary_failures"', alarms)
        normalized = " ".join(alarms.split())
        self.assertIn('namespace = "ER/Deploy"', normalized)
        self.assertIn('metric_name = "CanaryFailures"', normalized)
        self.assertIn("alarm_actions = [local.edge_alarm_topic_arn]", normalized)
        self.assertIn("ok_actions = [local.edge_alarm_topic_arn]", normalized)
        deploy_role = (ROOT / "infra/terraform/envs/prod/ci-deploy.tf").read_text()
        self.assertIn('"cloudwatch:PutMetricData"', deploy_role)
        self.assertIn('values   = ["ER/Deploy"]', deploy_role)

    def test_prod_deploy_runs_a_public_read_only_probe_around_the_release(self):
        workflow = (ROOT / ".github/workflows/deploy.yml").read_text()
        prod = workflow.split("  deploy-prod:\n", 1)[1]
        self.assertIn("issues: read", prod)
        self.assertIn('DEPLOY_PROBE_SOFT: "1"', prod)
        self.assertIn('CANARY_MODE: "auto"', prod)
        self.assertIn("PROBE_KEY_ROLE: ${{ inputs.exercise_flipback && 'admin' || 'viewer' }}", prod)
        self.assertIn("RUNS: ${{ inputs.exercise_flipback && 'on' || 'off' }}", prod)
        self.assertIn('WEB_URL: "https://dupezero.com"', prod)
        self.assertIn('API_URL: "https://api.dupezero.com"', prod)
        self.assertIn("Start the deploy probe", prod)
        self.assertIn("Wait for the deploy probe", prod)
        self.assertIn("bash scripts/ci/deploy-probe.sh launch", prod)
        for phase in ("deploy-inactive", "smoke", "cutover", "retire"):
            self.assertIn(f"bash scripts/ci/deploy-probe.sh mark {phase}", prod)
        self.assertIn("Deploy probe verdict", prod)
        self.assertIn("if: always() && steps.probe.outcome != 'skipped'", prod)

    def test_public_probe_urls_do_not_change_internal_setup_or_cleanup(self):
        probe = (ROOT / "scripts/ci/deploy-probe.sh").read_text()
        self.assertIn('PROBE_KEY_ROLE, value: "${PROBE_KEY_ROLE:-admin}"', probe)
        self.assertIn('WEB_URL, value: "${WEB_URL:-http://er-web:3000}"', probe)
        self.assertIn('API_URL, value: "${API_URL:-http://er-api:8000}"', probe)
        self.assertIn('CUSTOMER_API_URL, value: "${CUSTOMER_API_URL:-http://er-customer-api:8001}"', probe)
        self.assertIn("revoke_readonly_key", probe)
        script = (ROOT / "scripts/ci/deploy-probe.mjs").read_text()
        self.assertIn('const API = env("API_URL", "http://er-api:8000");', script)
        self.assertIn('const ROLE = env("PROBE_KEY_ROLE", "admin");', script)
        self.assertIn('env("CUSTOMER_API_URL", "http://er-customer-api:8001")', script)

    def test_rendered_prod_job_separates_setup_and_probe_edges(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            capture = root / "job.yaml"
            kubectl = bin_dir / "kubectl"
            kubectl.write_text(f"""#!/usr/bin/env bash
case "$*" in
  *"get svc er-web"*) printf 'blue\\n' ;;
  *"get deploy/web-api-blue"*) printf 'registry/er-web@sha256:old\\n' ;;
  *"apply -f -"*) cat > '{capture}' ;;
esac
""")
            kubectl.chmod(0o755)
            env = dict(
                os.environ,
                PATH=f"{bin_dir}:{os.environ['PATH']}",
                CI_NAMESPACE="app",
                PROBE_ID="contract",
                CANARY_MODE="auto",
                PROBE_KEY_ROLE="viewer",
                WEB_URL="https://dupezero.com",
                API_URL="https://api.dupezero.com",
                CUSTOMER_API_URL="https://api.dupezero.com",
                GITHUB_ENV=str(root / "github-env"),
            )
            result = subprocess.run(
                ["bash", str(ROOT / "scripts/ci/deploy-probe.sh"), "launch"],
                cwd=ROOT, env=env, capture_output=True, text=True, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            job = yaml.safe_load(capture.read_text())
            setup = job["spec"]["template"]["spec"]["initContainers"][0]
            probe = job["spec"]["template"]["spec"]["containers"][0]
            setup_env = {item["name"]: item.get("value") for item in setup["env"]}
            probe_env = {item["name"]: item.get("value") for item in probe["env"]}
            self.assertEqual(setup_env["API_URL"], "http://er-api:8000")
            self.assertEqual(setup_env["PROBE_KEY_ROLE"], "viewer")
            self.assertEqual(probe_env["WEB_URL"], "https://dupezero.com")
            self.assertEqual(probe_env["API_URL"], "https://api.dupezero.com")
            self.assertEqual(probe_env["INTERNAL_API_URL"], "http://er-api:8000")
            self.assertEqual(probe_env["CUSTOMER_API_URL"], "https://api.dupezero.com")
            self.assertEqual(setup_env["ASSISTANT_STREAM"], "off")
            self.assertEqual(probe_env["ASSISTANT_STREAM"], "off")
            self.assertEqual(probe_env["EXPECT_FLIPBACK"], "0")
            self.assertNotIn("OPERATOR_TOKEN", probe_env)

    def test_control_plane_mutation_manifest_is_logged_before_cutover(self):
        workflow = (ROOT / ".github/workflows/deploy.yml").read_text()
        prod = workflow.split("  deploy-prod:\n", 1)[1]
        self.assertLess(prod.index("name: Deploy the inactive colour"), prod.index("name: Report the read-only control-plane mutation manifest"))
        self.assertLess(prod.index("name: Report the read-only control-plane mutation manifest"), prod.index("name: Cut over"))
        script = (ROOT / "scripts/ci/deploy-migration-plan.sh").read_text()
        self.assertIn("er-server migrate --plan --json", script)

    def test_runbook_covers_the_verdict_drain_and_flip_back(self):
        runbook = (ROOT / ".claude/skills/ci-and-supply-chain/references/deploy-canary.md").read_text()
        self.assertIn("api.dupezero.com", runbook)
        self.assertIn("deploy-probe.sh stop", runbook)
        self.assertIn("deploy-cutover.sh", runbook)
        self.assertIn("CanaryFailures", runbook)


if __name__ == "__main__":
    unittest.main()
