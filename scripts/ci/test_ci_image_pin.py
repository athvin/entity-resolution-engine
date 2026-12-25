from pathlib import Path
import json
import os
import subprocess
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]


class ImagePinContract(unittest.TestCase):
    def test_planning_templates_remain_mounted(self):
        current = "b" * 64
        old = "a" * 64
        rendered = subprocess.check_output([
            "helm", "template", "er-platform", "infra/k8s/charts/er-platform",
            "--namespace", "ci", "--set", "developer=ci",
            "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0",
            "--set", f"images.api.digest=sha256:{current}",
            "--set-json", f'executor.retainedDigests=["sha256:{old}"]',
        ], cwd=ROOT, text=True)
        documents = [doc for doc in yaml.safe_load_all(rendered) if doc]
        configmaps = {doc["metadata"]["name"]: doc for doc in documents if doc.get("kind") == "ConfigMap" and doc["metadata"]["name"].startswith("er-task-template")}
        self.assertEqual(set(configmaps), {"er-task-template", f"er-task-template-sha256-{old}"})
        templates = "\n".join(yaml.safe_dump(doc) for doc in configmaps.values())
        self.assertIn(f"er-api@sha256:{current}", templates)
        self.assertIn(f"er-api@sha256:{old}", templates)
        dispatcher = next(doc for doc in documents if doc.get("kind") == "Deployment" and doc["metadata"]["name"] == "er-dispatcher")
        spec = dispatcher["spec"]["template"]["spec"]
        container = spec["containers"][0]
        self.assertIn(
            {"name": "ER_TASK_TEMPLATE_HISTORY_DIR", "value": "/etc/er/task-templates"},
            container["env"],
        )
        mounts = container["volumeMounts"]
        self.assertIn(
            {"name": f"task-template-sha256-{old[:12]}", "mountPath": f"/etc/er/task-templates/sha256:{old}", "readOnly": True},
            mounts,
        )
        self.assertIn(
            {"name": f"task-template-sha256-{old[:12]}", "configMap": {"name": f"er-task-template-sha256-{old}"}},
            spec["volumes"],
        )

    def test_preflight_is_wired_into_staging_and_cutover(self):
        inactive = (ROOT / "scripts/ci/deploy-inactive-colour.sh").read_text()
        self.assertIn("bash scripts/ci/deploy-preflight-images.sh", inactive)
        self.assertIn('executor.retainedDigests={$retained}', inactive)
        self.assertIn('executor.retainedDigests=[]', inactive)
        cutover = (ROOT / "scripts/ci/deploy-cutover.py").read_text()
        self.assertIn("executor.retainedDigests", cutover)
        self.assertIn("RETAINED_DIGESTS", cutover)
        main = (ROOT / "rust/crates/er-server/src/main.rs").read_text()
        self.assertIn('Some("active-image-digests")', main)

    def test_preflight_discovers_and_checks_every_digest(self):
        old = "a" * 64
        new = "b" * 64
        with tempfile.TemporaryDirectory() as directory:
            bin_dir = Path(directory) / "bin"
            bin_dir.mkdir()
            log = Path(directory) / "commands"
            dry_run = '{"spec":{"template":{"spec":{"containers":[{"command":["er-server","migrate-tenants"],"args":[]}]}}}}'
            kubectl = bin_dir / "kubectl"
            kubectl.write_text(f"""#!/bin/sh
printf '%s\\n' \"$*\" >> '{log}'
case \"$*\" in
  *create*--dry-run=client*) printf '%s\\n' '{dry_run}' ;;
  *create*-f*) cat > '{log}.manifest' ;;
  *status.succeeded*) printf '1\\n' ;;
  *status.failed*) printf '0\\n' ;;
  *logs*) printf 'sha256:{old}\\n' ;;
esac
""")
            kubectl.chmod(0o755)
            aws = bin_dir / "aws"
            aws.write_text(f"#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}.aws'\n")
            aws.chmod(0o755)
            env = dict(
                os.environ,
                PATH=f"{bin_dir}:{os.environ['PATH']}",
                CI_NAMESPACE="ci",
                DEPLOY_SHA="abcdef1234567890",
                NEW_API=f"sha256:{new}",
                AWS_REGION="us-east-2",
            )
            result = subprocess.run(
                ["bash", str(ROOT / "scripts/ci/deploy-preflight-images.sh")],
                cwd=ROOT,
                env=env,
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, f"sha256:{old}")
            commands = log.read_text() + (Path(f"{log}.aws")).read_text()
            self.assertIn("--dry-run=client", commands)
            self.assertNotIn("patch job", commands)
            self.assertIn(f"imageDigest=sha256:{old}", commands)
            self.assertIn(f"imageDigest=sha256:{new}", commands)
            manifest = json.loads(Path(f"{log}.manifest").read_text())
            container = manifest["spec"]["template"]["spec"]["containers"][0]
            self.assertEqual(container["image"], f"797781631727.dkr.ecr.us-east-2.amazonaws.com/er-api@sha256:{new}")
            self.assertEqual(container["command"], ["er-server"])
            self.assertEqual(container["args"], ["active-image-digests"])


if __name__ == "__main__":
    unittest.main()
