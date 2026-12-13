from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]


class StaticAssetContract(unittest.TestCase):
    def test_build_id_is_the_commit_sha(self):
        config = (ROOT / "frontend/next.config.ts").read_text()
        self.assertIn("generateBuildId", config)
        self.assertIn("process.env.GIT_SHA", config)

    def test_image_carries_previous_static_chunks(self):
        dockerfile = (ROOT / "frontend/Dockerfile").read_text()
        self.assertIn("previous-static /previous-static", dockerfile)
        self.assertIn("cp -R /previous-static/. /app/.next/static/", dockerfile)
        self.assertTrue((ROOT / "frontend/previous-static/.gitkeep").exists())

    def test_workflow_archives_the_previous_image_and_passes_the_sha(self):
        workflow = (ROOT / ".github/workflows/images.yml").read_text()
        self.assertIn("bash scripts/ci/images-previous-static.sh", workflow)
        self.assertIn('- "scripts/ci/images-previous-static.sh"', workflow)
        self.assertIn("GIT_SHA=", workflow)
        helper = ROOT / "scripts/ci/images-previous-static.sh"
        self.assertTrue(helper.exists())
        self.assertIn("git merge-base --is-ancestor", helper.read_text())
        self.assertNotIn("[:100]", helper.read_text())
        self.assertIn("imageTags[?length(@) == 40][0]", helper.read_text())

    def test_weighted_listener_rules_enable_group_stickiness(self):
        edge = (ROOT / "infra/terraform/envs/prod/edge.tf").read_text()
        for name in ["api_v1", "browser_assets"]:
            block = edge.split(f'resource "aws_lb_listener_rule" "{name}"', 1)[1].split("condition", 1)[0]
            self.assertIn("stickiness", block)
            self.assertIn("enabled = true", " ".join(block.split()))
            self.assertIn("duration = 300", " ".join(block.split()))

    def test_web_overlap_uses_short_alb_cookie_stickiness(self):
        edge = (ROOT / "infra/terraform/envs/prod/edge.tf").read_text()
        web = edge.split('resource "aws_lb_target_group" "web"', 1)[1].split('variable "customer_api_traffic_percent"', 1)[0]
        self.assertIn("stickiness", web)
        self.assertIn('type            = "lb_cookie"', web)
        self.assertIn("cookie_duration = 300", web)


if __name__ == "__main__":
    unittest.main()
