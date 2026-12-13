from pathlib import Path
import os
import re
import subprocess
import tempfile
import unittest

import jmespath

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
        self.assertIn("git fetch --no-tags origin", helper.read_text())
        self.assertNotIn("[:100]", helper.read_text())
        self.assertIn("imageTags[?length(@) == `40`]", helper.read_text())
        detect = (ROOT / "scripts/ci/images-detect.sh").read_text()
        self.assertIn("^scripts/ci/images-previous-static.sh$", detect)
        self.assertIn('echo "frontend=true"', detect)

    def test_archive_helper_change_builds_the_web_image(self):
        with tempfile.TemporaryDirectory() as directory:
            repo = Path(directory)
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            helper = repo / "scripts/ci/images-previous-static.sh"
            helper.parent.mkdir(parents=True)
            helper.write_text("initial\n")
            subprocess.run(["git", "add", str(helper)], cwd=repo, check=True)
            subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "initial"], cwd=repo, check=True)
            sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
            helper.write_text("changed\n")
            subprocess.run(["git", "add", str(helper)], cwd=repo, check=True)
            subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-qm", "changed"], cwd=repo, check=True)
            output = repo / "output"
            env = dict(os.environ, EVENT="push", BEFORE=sha, SHA=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip(), GITHUB_OUTPUT=str(output))
            subprocess.run(["bash", str(ROOT / "scripts/ci/images-detect.sh")], cwd=repo, env=env, check=True)
            self.assertIn("frontend=true", output.read_text())
            self.assertNotIn("rust=true", output.read_text())

    def test_ecr_query_selects_the_commit_tag(self):
        helper = (ROOT / "scripts/ci/images-previous-static.sh").read_text()
        query = re.search(r"--query '([^']+)'", helper).group(1)
        sha = "a" * 40
        images = {"imageDetails": [{"imagePushedAt": 1, "imageTags": ["latest", sha], "imageDigest": "sha256:a"}]}
        self.assertEqual(jmespath.search(query, images), [[[sha], "sha256:a"]])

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
