import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]


class Completed:
    def __init__(self, stdout=""):
        self.stdout = stdout


class DisruptionRunner:
    def __init__(self, module, original, association):
        self.module = module
        self.original = original
        self.current = original
        self.projected = original
        self.association = association
        self.generation = 0
        self.projected_generation = 0
        self.puts = []
        self.annotations = []
        self.drains = []
        self.cordons = []
        self.uncordons = []
        self.drained = False
        self.evidence = Path(tempfile.mkdtemp()) / "evidence.json"
        self.old_environ = dict(os.environ)
        os.environ.update(
            CI_NAMESPACE="app",
            CLUSTER="er-prod",
            AWS_REGION="us-east-2",
            DISRUPTION_EVIDENCE=str(self.evidence),
            DISRUPTION_TIMEOUT_SECONDS="2",
            DISRUPTION_POLL_SECONDS="0",
        )

    def close(self):
        os.environ.clear()
        os.environ.update(self.old_environ)

    def pods(self):
        if self.drained:
            if not self.uncordons:
                return [self.pod("uid-0-1", "node-1")]
            return [self.pod("uid-0-1", "node-1"), self.pod("uid-drain-0", "node-0")]
        if self.projected_generation != self.generation:
            self.generation = self.projected_generation
        return [self.pod(f"uid-{self.generation}-{index}", f"node-{index}") for index in range(2)]

    @staticmethod
    def pod(uid, node):
        return {
            "metadata": {"name": f"web-{uid}", "uid": uid},
            "spec": {"nodeName": node, "serviceAccountName": "er-api"},
            "status": {
                "phase": "Running",
                "containerStatuses": [{"name": "er-server", "ready": True}, {"name": "er-web", "ready": True}],
            },
        }

    def __call__(self, args, allow_failure=False, redact=()):
        if args[:4] == ["aws", "secretsmanager", "get-secret-value", "--secret-id"]:
            return Completed(json.dumps({"SecretString": self.current, "VersionId": f"v{len(self.puts)}"}))
        if args[:3] == ["aws", "secretsmanager", "put-secret-value"]:
            payload = args[args.index("--secret-string") + 1]
            self.puts.append(payload)
            self.current = payload
            return Completed("{}")
        if args[:4] == ["aws", "eks", "list-pod-identity-associations", "--cluster-name"]:
            return Completed(json.dumps({"associations": [self.association]}))
        if args[:3] == ["kubectl", "-n", "reloader"]:
            if args[3:6] == ["rollout", "status", "deploy/reloader-reloader"]:
                return Completed("")
        if args[:3] == ["kubectl", "-n", "app"]:
            rest = args[3:]
            if rest[:3] == ["get", "svc", "er-web"]:
                return Completed("blue")
            if rest[:3] == ["get", "pods", "-l"]:
                return Completed(json.dumps({"items": self.pods()}))
            if rest[:2] == ["get", "secret"] and rest[2] == "er-erserver-env":
                data = {key: self.module.base64.b64encode(value.encode()).decode() for key, value in json.loads(self.projected).items()}
                return Completed(json.dumps({"data": data}))
            if rest[:2] == ["get", "pdb"]:
                return Completed(json.dumps({
                    "spec": {"minAvailable": 1},
                    "status": {"currentHealthy": 2, "desiredHealthy": 1, "disruptionsAllowed": 1, "expectedPods": 2},
                }))
            if rest[:3] == ["annotate", "externalsecret", "er-erserver"]:
                self.annotations.append(rest[3])
                self.projected = self.current
                self.projected_generation += 1
                return Completed("")
            if rest[:2] == ["rollout", "status"]:
                return Completed("")
            if rest[0] in ("logs", "exec"):
                return Completed("")
            if rest[:2] == ["cordon", "node-0"]:
                self.cordons.append("node-0")
                return Completed("")
            if rest[:2] == ["uncordon", "node-0"]:
                self.uncordons.append("node-0")
                return Completed("")
            if rest[:2] == ["drain", "node-0"]:
                self.drains.append(rest)
                self.drained = True
                return Completed("")
        raise AssertionError(f"unexpected command: {args}")


class DisruptionTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = cls.spec = importlib.util.spec_from_file_location("deploy_disruption", ROOT / "scripts/ci/deploy-disruption.py")
        cls.module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(cls.module)

    def setUp(self):
        self.original = json.dumps({"ERSERVER_DSN": "secret-dsn", "ERSERVER_OPERATOR_TOKEN": "secret-token"})
        self.association = {"associationArn": "arn:aws:eks:association", "associationId": "assoc", "roleArn": "arn:aws:iam::role/er-api"}
        self.runner = DisruptionRunner(self.module, self.original, self.association)

    def tearDown(self):
        self.runner.close()

    def test_secret_rotation_replaces_both_replicas_and_restores_every_value(self):
        evidence = self.module.main(["secret"], runner=self.runner, sleeper=lambda _: None)
        self.assertEqual(len(self.runner.puts), 2)
        rotated = json.loads(self.runner.puts[0])
        self.assertIn(self.module.NONCE_KEY, rotated)
        for key, value in json.loads(self.original).items():
            self.assertEqual(rotated[key], value)
        self.assertEqual(json.loads(self.runner.puts[1]), json.loads(self.original))
        self.assertTrue(evidence["secretRotation"]["reloaderReady"])
        self.assertEqual(evidence["secretRotation"]["status"], "passed")
        self.assertEqual(len(self.runner.annotations), 2)
        self.assertEqual([pod["uid"] for pod in evidence["secretRotation"]["before"]["pods"]], ["uid-0-0", "uid-0-1"])
        self.assertEqual([pod["uid"] for pod in evidence["secretRotation"]["afterNonce"]["pods"]], ["uid-1-0", "uid-1-1"])
        self.assertEqual([pod["uid"] for pod in evidence["secretRotation"]["afterRestore"]["pods"]], ["uid-2-0", "uid-2-1"])
        serialized = json.dumps(evidence)
        self.assertNotIn("secret-dsn", serialized)
        self.assertNotIn("secret-token", serialized)

    def test_secret_is_restored_when_rollout_observation_fails(self):
        original_wait = self.module.wait_rollout

        def fail_first(*args, **kwargs):
            self.module.wait_rollout = original_wait
            raise RuntimeError("synthetic rollout failure")

        self.module.wait_rollout = fail_first
        try:
            with self.assertRaisesRegex(RuntimeError, "synthetic rollout failure"):
                self.module.main(["secret"], runner=self.runner, sleeper=lambda _: None)
        finally:
            self.module.wait_rollout = original_wait
        self.assertEqual(json.loads(self.runner.puts[-1]), json.loads(self.original))
        self.assertEqual(json.loads(self.runner.current), json.loads(self.original))
        evidence = json.loads(self.runner.evidence.read_text())
        self.assertEqual(evidence["secretRotation"]["status"], "failed")
        self.assertTrue(evidence["secretRotation"]["sourceRestoredOnCleanup"])
        self.assertIn("currentPods", evidence["secretRotation"])

    def test_node_drain_evicts_one_replica_and_restores_scheduling(self):
        evidence = self.module.main(["drain"], runner=self.runner, sleeper=lambda _: None)
        self.assertEqual(self.runner.cordons, ["node-0"])
        self.assertEqual(self.runner.uncordons, ["node-0"])
        self.assertEqual(len(self.runner.drains), 1)
        drain = self.runner.drains[0]
        self.assertIn("--delete-emptydir-data", drain)
        self.assertIn("--grace-period=-1", drain)
        self.assertIn("--timeout=65m", drain)
        self.assertIn("app.kubernetes.io/name=web-api,app.kubernetes.io/instance=er-platform,er.dupezero.com/color=blue", drain)
        self.assertEqual(evidence["nodeDrain"]["evictedUid"], "uid-0-0")
        self.assertEqual(evidence["nodeDrain"]["survivingUid"], "uid-0-1")
        self.assertEqual(evidence["nodeDrain"]["pdb"]["minAvailable"], 1)
        self.assertEqual(evidence["nodeDrain"]["podIdentity"]["roleArn"], self.association["roleArn"])
    def test_probe_pod_survives_cluster_consolidation(self):
        probe = (ROOT / "scripts/ci/deploy-probe.sh").read_text()
        self.assertIn("karpenter.sh/do-not-disrupt: \"true\"", probe)

    def test_oidc_session_covers_the_forced_drain_window(self):
        role = (ROOT / "infra/terraform/envs/prod/ci-deploy.tf").read_text()
        workflow = (ROOT / ".github/workflows/deploy.yml").read_text()
        self.assertIn("max_session_duration = 10800", role)
        self.assertIn("role-duration-seconds: 10800", workflow)
        self.assertIn("timeout-minutes: 180", workflow)


if __name__ == "__main__":
    unittest.main()
