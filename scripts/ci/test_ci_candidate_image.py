import json
import os
from pathlib import Path
import stat
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/ci/deploy-candidate-image.sh"
EXPECTED = "sha256:" + "a" * 64
OTHER = "sha256:" + "b" * 64


class CandidateImageGate(unittest.TestCase):
    def run_gate(self, deployment_image=EXPECTED, runtime_image=EXPECTED, terminating_old=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            deployment = {
                "spec": {"template": {"spec": {"containers": [{"name": "er-server", "image": f"repo@{deployment_image}"}]}}}
            }
            pod = {
                "metadata": {"name": "web-api-blue-test", "labels": {"app.kubernetes.io/name": "web-api", "er.dupezero.com/color": "blue"}},
                "spec": {"containers": [{"name": "er-server", "image": f"repo@{deployment_image}"}]},
                "status": {"phase": "Running", "containerStatuses": [{"name": "er-server", "ready": True, "imageID": f"containerd://{runtime_image}"}]},
            }
            items = [pod]
            if terminating_old:
                old = json.loads(json.dumps(pod))
                old["metadata"]["name"] = "web-api-blue-old"
                old["metadata"]["deletionTimestamp"] = "2026-12-14T18:09:00Z"
                old["spec"]["containers"][0]["image"] = f"repo@{OTHER}"
                old["status"]["containerStatuses"][0]["imageID"] = f"containerd://{OTHER}"
                items.append(old)
            (root / "deployment.json").write_text(json.dumps(deployment))
            (root / "pods.json").write_text(json.dumps({"items": items}))
            kubectl = root / "kubectl"
            kubectl.write_text(
                "#!/usr/bin/env bash\n"
                "case \"$*\" in\n"
                "  *'get deploy/web-api-blue -o json'*) cat \"$FIXTURE/deployment.json\" ;;\n"
                "  *'get pods -o json'*) cat \"$FIXTURE/pods.json\" ;;\n"
                "  *) exit 2 ;;\n"
                "esac\n"
            )
            kubectl.chmod(kubectl.stat().st_mode | stat.S_IXUSR)
            env = dict(
                os.environ,
                PATH=f"{root}:{os.environ['PATH']}",
                FIXTURE=directory,
                CI_NAMESPACE="app",
                TARGET="blue",
                EXPECTED_IMAGE=EXPECTED,
            )
            return subprocess.run(["bash", str(SCRIPT)], cwd=ROOT, env=env, capture_output=True, text=True, check=False)

    def test_current_candidate_passes(self):
        result = self.run_gate()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("web-api-blue-test", result.stdout)
        self.assertIn(EXPECTED, result.stdout)

    def test_terminating_previous_replica_is_ignored(self):
        result = self.run_gate(terminating_old=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("web-api-blue-test", result.stdout)
        self.assertNotIn("web-api-blue-old", result.stdout)

    def test_declared_image_mismatch_fails_before_cutover(self):
        result = self.run_gate(deployment_image=OTHER)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(OTHER, result.stderr)
        self.assertIn(EXPECTED, result.stderr)

    def test_runtime_may_name_an_equivalent_resolved_image_index(self):
        result = self.run_gate(runtime_image=OTHER)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(OTHER, result.stdout)
        self.assertIn(EXPECTED, result.stdout)

    def test_inactive_deploy_runs_the_gate(self):
        inactive = (ROOT / "scripts/ci/deploy-inactive-colour.sh").read_text()
        rollout = inactive.index('rollout status "deploy/web-api-$TARGET"')
        gate = inactive.index("deploy-candidate-image.sh")
        assets = inactive.index("the candidate is missing the selected workspace asset image digest")
        self.assertLess(rollout, gate)
        self.assertLess(gate, assets)


if __name__ == "__main__":
    unittest.main()
