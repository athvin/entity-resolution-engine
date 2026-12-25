from pathlib import Path
import subprocess
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]


class ShutdownContract(unittest.TestCase):
    def test_both_containers_wait_for_external_connections(self):
        rendered = subprocess.check_output([
            "helm", "template", "er-platform", "infra/k8s/charts/er-platform",
            "--namespace", "ci", "--set", "developer=ci",
            "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0",
            "--set", "color.green.replicas=1",
        ], cwd=ROOT, text=True)
        documents = [doc for doc in yaml.safe_load_all(rendered) if doc]
        deployment = next(doc for doc in documents if doc.get("kind") == "Deployment" and doc["metadata"]["name"] == "web-api-blue")
        spec = deployment["spec"]["template"]["spec"]
        self.assertEqual(spec["terminationGracePeriodSeconds"], 3600)
        containers = {container["name"]: container for container in spec["containers"]}
        hooks = [containers[name]["lifecycle"]["preStop"]["exec"]["command"] for name in ("er-web", "er-server")]
        self.assertEqual(hooks[0], hooks[1])
        self.assertEqual(hooks[0][:2], ["/bin/sh", "-c"])
        script = hooks[0][2]
        self.assertIn("sleep 45", script)
        for port in ("0BB8", "1F41", "1F42"):
            self.assertIn(port, script)
        self.assertIn("remaining=710", script)
        self.assertNotIn("sleep:", containers["er-web"]["lifecycle"]["preStop"])
        syntax = subprocess.run(["/bin/sh", "-n"], input=script, text=True, capture_output=True, check=False)
        self.assertEqual(syntax.returncode, 0, syntax.stderr)

    def test_alb_and_node_connection_timeouts_cover_each_other(self):
        edge = (ROOT / "infra/terraform/envs/prod/edge.tf").read_text()
        self.assertEqual(edge.count("deregistration_delay = 3600"), 3)
        self.assertIn("idle_timeout = 60", edge)
        dockerfile = (ROOT / "frontend/Dockerfile").read_text()
        self.assertIn("KEEP_ALIVE_TIMEOUT=65000", dockerfile)

    def test_readiness_short_circuits_when_sigterm_starts(self):
        shutdown = (ROOT / "rust/crates/er-server/src/shutdown.rs").read_text()
        server = (ROOT / "rust/crates/er-server/src/lib.rs").read_text()
        self.assertIn("TERMINATING.store(true", shutdown)
        readyz = server.split("async fn readyz", 1)[1].split("\n}", 1)[0]
        self.assertIn("shutdown::is_terminating()", readyz)
        self.assertIn("shutting-down", readyz)


if __name__ == "__main__":
    unittest.main()
