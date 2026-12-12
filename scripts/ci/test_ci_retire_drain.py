import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/ci/deploy-retire-colour.sh"


class RetirementDrain(unittest.TestCase):
    def run_with_count(self, output):
        with tempfile.TemporaryDirectory() as directory:
            bin_dir = Path(directory) / "bin"
            bin_dir.mkdir()
            kubectl = bin_dir / "kubectl"
            kubectl.write_text(f"#!/bin/sh\ncase \"$*\" in *'scale'*) printf 'scaled\\n';; esac\nprintf '%s\\n' '{output}'\n")
            kubectl.chmod(0o755)
            env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}", CI_NAMESPACE="ci", LIVE="blue", RETIRE_DRAIN_INTERVAL="0", RETIRE_DRAIN_SECONDS="1")
            return subprocess.run(["bash", str(SCRIPT)], cwd=ROOT, env=env, capture_output=True, text=True)

    def test_waits_for_zero_before_scaling(self):
        with tempfile.TemporaryDirectory() as directory:
            bin_dir = Path(directory) / "bin"
            bin_dir.mkdir()
            state = Path(directory) / "count"
            state.write_text("2")
            kubectl = bin_dir / "kubectl"
            kubectl.write_text("#!/bin/sh\n" + "case \"$*\" in\n  *'get pods'*)\n" + "    n=$(cat \"$COUNT_FILE\")\n    printf '%s\\n' \"$n\"\n    ;;\n  *'exec'*)\n" + "    n=$(cat \"$COUNT_FILE\")\n    if [ \"$n\" -gt 0 ]; then n=$((n - 1)); else n=0; fi\n    printf '%s\\n' \"$n\" > \"$COUNT_FILE\"\n    printf '%s\\n' \"$n\"\n    ;;\n  *'scale'*)\n" + "    cat \"$COUNT_FILE\"\n    ;;\nesac\n")
            kubectl.chmod(0o755)
            env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}", COUNT_FILE=str(state), CI_NAMESPACE="ci", LIVE="blue", RETIRE_DRAIN_INTERVAL="0", RETIRE_DRAIN_SECONDS="5")
            done = subprocess.run(["bash", str(SCRIPT)], cwd=ROOT, env=env, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertEqual(state.read_text().strip(), "0")

    def test_timeout_does_not_kill_active_connections(self):
        done = self.run_with_count("1")
        self.assertNotEqual(done.returncode, 0)
        self.assertNotIn("scaled", done.stdout)

    def test_idle_loopback_api_keepalive_does_not_block_retirement(self):
        script = SCRIPT.read_text()
        self.assertIn("[3000, 8001, 8002].includes(port)", script)
        self.assertNotIn("8000, 8001", script)

    def test_grace_covers_the_export_window(self):
        chart = (ROOT / "infra/k8s/charts/er-platform/templates/deployment-web-api.yaml").read_text()
        self.assertIn("terminationGracePeriodSeconds: 3600", chart)


if __name__ == "__main__":
    unittest.main()
