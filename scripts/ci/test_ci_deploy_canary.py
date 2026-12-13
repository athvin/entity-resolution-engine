from pathlib import Path
import unittest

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

    def test_runbook_covers_the_verdict_drain_and_flip_back(self):
        runbook = (ROOT / ".claude/skills/ci-and-supply-chain/references/deploy-canary.md").read_text()
        self.assertIn("api.dupezero.com", runbook)
        self.assertIn("deploy-probe.sh stop", runbook)
        self.assertIn("deploy-cutover.sh", runbook)
        self.assertIn("CanaryFailures", runbook)


if __name__ == "__main__":
    unittest.main()
