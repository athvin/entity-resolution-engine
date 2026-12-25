import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class PipelineImageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.directory = Path(self.tmp.name)
        self.bin = self.directory / "bin"
        self.bin.mkdir()
        self.log = self.directory / "calls"
        self.manifest = self.directory / "live.yaml"
        self.manifest.write_text("kind: Deployment\n")
        self.executable("helm", 'printf "%s\\n" "$@" >> "$CALL_LOG"\n')
        self.executable(
            "kubectl",
            'printf "%s\\n" "$*" >> "$CALL_LOG"\n'
            'case "$*" in\n'
            '  *create*--dry-run=client*) printf \'{"spec":{"template":{"spec":{"containers":[{}]}}}}\n\';;\n'
            '  *create*-f*) cat > "$CALL_LOG.manifest";;\n'
            '  *status.succeeded*) printf "1\\n";;\n'
            '  *status.failed*) printf "0\\n";;\n'
            '  *logs*) printf "sha256:oldapi\\n";;\n'
            '  *workspace-assets*) printf "registry/er-workspace-assets@sha256:newassets\\n";;\n'
            '  *"get deploy/web-api-green -o json"*) printf \'{"spec":{"template":{"spec":{"containers":[{"name":"er-server","image":"registry/er-api@sha256:newapi"}]}}}}\\n\';;\n'
            '  *"get pods -o json"*) printf \'{"items":[{"metadata":{"name":"candidate","labels":{"app.kubernetes.io/name":"web-api","er.dupezero.com/color":"green"}},"spec":{"containers":[{"name":"er-server","image":"registry/er-api@sha256:newapi"}]},"status":{"phase":"Running","containerStatuses":[{"name":"er-server","ready":true,"imageID":"containerd://sha256:newapi"}]}}]}\\n\';;\n'
            'esac\n',
        )
        self.executable("aws", 'exit 0\n')

    def executable(self, name, body):
        path = self.bin / name
        path.write_text(f"#!/usr/bin/env bash\nset -euo pipefail\n{body}")
        path.chmod(0o755)

    def environment(self, **changes):
        env = dict(
            os.environ,
            PATH=f"{self.bin}:{os.environ['PATH']}",
            CALL_LOG=str(self.log),
            CI_NAMESPACE="app",
            LIVE="blue",
            TARGET="green",
            FIRST="false",
            LIVE_MANIFEST=str(self.manifest),
            LIVE_API="sha256:oldapi",
            NEW_API="sha256:newapi",
            NEW_WEB="sha256:newweb",
            NEW_WORKSPACE_ASSETS="sha256:newassets",
            FS="fs-test",
            AP="ap-test",
            BROWSER_AP="ap-browser",
            MIGRATION_HELM_TIMEOUT_MINUTES="35",
        )
        env.update(changes)
        return env

    def run_script(self, name, env):
        return subprocess.run(
            ["bash", str(ROOT / "scripts/ci" / name)],
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )

    def test_inactive_deploy_preserves_live_runtime_and_uses_candidate_migrator(self):
        result = self.run_script("deploy-inactive-colour.sh", self.environment())
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.log.read_text().splitlines()
        self.assertIn("images.api.digest=sha256:oldapi", calls)
        self.assertIn("images.migrator.digest=sha256:newapi", calls)
        self.assertNotIn("images.api.digest=sha256:newapi", calls)
        self.assertIn("executor.retainedDigests={sha256:oldapi}", calls)

    def test_inactive_deploy_uses_an_empty_json_list_without_retained_digests(self):
        self.executable(
            "kubectl",
            'printf "%s\\n" "$*" >> "$CALL_LOG"\n'
            'case "$*" in\n'
            '  *create*--dry-run=client*) printf \'{"spec":{"template":{"spec":{"containers":[{}]}}}}\\n\';;\n'
            '  *create*-f*) cat > "$CALL_LOG.manifest";;\n'
            '  *status.succeeded*) printf "1\\n";;\n'
            '  *status.failed*) printf "0\\n";;\n'
            '  *logs*) printf "\\n";;\n'
            '  *workspace-assets*) printf "registry/er-workspace-assets@sha256:newassets\\n";;\n'
            '  *"get deploy/web-api-green -o json"*) printf \'{"spec":{"template":{"spec":{"containers":[{"name":"er-server","image":"registry/er-api@sha256:newapi"}]}}}}\\n\';;\n'
            '  *"get pods -o json"*) printf \'{"items":[{"metadata":{"name":"candidate","labels":{"app.kubernetes.io/name":"web-api","er.dupezero.com/color":"green"}},"spec":{"containers":[{"name":"er-server","image":"registry/er-api@sha256:newapi"}]},"status":{"phase":"Running","containerStatuses":[{"name":"er-server","ready":true,"imageID":"containerd://sha256:newapi"}]}}]}\\n\';;\n'
            'esac\n',
        )
        result = self.run_script("deploy-inactive-colour.sh", self.environment())
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.log.read_text().splitlines()
        self.assertIn("--set-json", calls)
        self.assertIn("executor.retainedDigests=[]", calls)
        self.assertNotIn("executor.retainedDigests={}", calls)

    def test_first_install_uses_the_candidate_for_both(self):
        result = self.run_script(
            "deploy-inactive-colour.sh",
            self.environment(FIRST="true", LIVE_API=""),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.log.read_text().splitlines()
        self.assertIn("images.api.digest=sha256:newapi", calls)
        self.assertIn("images.migrator.digest=sha256:newapi", calls)

    def test_tenant_sweep_uses_the_active_drift_template_and_reports(self):
        self.executable(
            "kubectl",
            'printf "%s\\n" "$*" >> "$CALL_LOG"\n'
            'case "$*" in\n'
            '  *"create job"*) printf "created\\n";;\n'
            '  *"get job"*) printf \'{"status":{"succeeded":1}}\\n\';;\n'
            '  *"logs job"*) printf "demo/default current nothing pending\\n";;\n'
            'esac\n',
        )
        result = self.run_script(
            "deploy-tenant-sweep.sh",
            self.environment(DEPLOY_SHA="0123456789abcdef"),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.log.read_text()
        self.assertIn("create job er-tenant-migrate-0123456789ab --from=cronjob/er-tenant-drift", calls)
        self.assertIn("logs job/er-tenant-migrate-0123456789ab", calls)
        self.assertIn("delete job er-tenant-migrate-0123456789ab", calls)

    def test_failed_tenant_sweep_prints_logs_and_stays(self):
        self.executable(
            "kubectl",
            'printf "%s\\n" "$*" >> "$CALL_LOG"\n'
            'case "$*" in\n'
            '  *"get job"*) printf \'{"status":{"failed":1}}\\n\';;\n'
            '  *"logs job"*) printf "demo/default breaking retype\\n";;\n'
            'esac\n',
        )
        result = self.run_script(
            "deploy-tenant-sweep.sh",
            self.environment(DEPLOY_SHA="0123456789abcdef"),
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("demo/default breaking retype", result.stdout)
        self.assertEqual(self.log.read_text().count("delete job"), 1, "only the stale-job cleanup runs")
    def test_manual_deploy_can_use_current_automation_for_an_older_image(self):
        workflow = (ROOT / ".github/workflows/deploy.yml").read_text()
        self.assertIn("automation_sha:", workflow)
        self.assertIn("ref: ${{ github.event.inputs.automation_sha || env.DEPLOY_SHA }}", workflow)

    def test_read_colour_exports_the_live_api_digest(self):
        self.executable(
            "kubectl",
            'case "$*" in\n'
            '  *"get svc er-web"*) printf "blue\\n";;\n'
            '  *"get deploy web-api-blue"*"image}"*) printf "registry/er-api@sha256:oldapi\\n";;\n'
            '  *"get deploy web-api-blue"*) printf "\\n";;\n'
            'esac\n',
        )
        self.executable(
            "helm",
            'case "$*" in\n'
            '  *history*) printf \'[{"revision":1,"status":"deployed"}]\\n\';;\n'
            '  *"get manifest"*) printf \'kind: Deployment\\nmetadata:\\n  name: web-api-blue\\n  namespace: app\\n\';;\n'
            'esac\n',
        )
        output = self.directory / "github-output"
        result = self.run_script(
            "deploy-read-colour.sh",
            self.environment(GITHUB_OUTPUT=str(output), RUNNER_TEMP=str(self.directory)),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("live_api=sha256:oldapi", output.read_text())


if __name__ == "__main__":
    unittest.main()
