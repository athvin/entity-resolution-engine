from pathlib import Path
import subprocess
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]


def render(*values_files):
    args = [
        "helm", "template", "er-platform", "infra/k8s/charts/er-platform",
        "--namespace", "ci", "--set", "developer=ci",
        "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0",
    ]
    for values_file in values_files:
        args.extend(["--values", values_file])
    rendered = subprocess.check_output(args, cwd=ROOT, text=True)
    return [doc for doc in yaml.safe_load_all(rendered) if doc]


class RollingReplicaContract(unittest.TestCase):
    def test_active_colour_survives_one_replica_replacement(self):
        documents = render()
        deployments = {
            doc["metadata"]["name"]: doc for doc in documents
            if doc.get("kind") == "Deployment" and doc["metadata"]["name"].startswith("web-api-")
        }
        self.assertEqual(deployments["web-api-blue"]["spec"]["replicas"], 2)
        self.assertEqual(deployments["web-api-green"]["spec"]["replicas"], 0)
        spec = deployments["web-api-blue"]["spec"]
        self.assertEqual(spec["minReadySeconds"], 45)
        self.assertEqual(spec["strategy"], {
            "type": "RollingUpdate",
            "rollingUpdate": {"maxSurge": 1, "maxUnavailable": 0},
        })
        spread = spec["template"]["spec"]["topologySpreadConstraints"]
        self.assertEqual(spread, [{
            "maxSkew": 1,
            "topologyKey": "kubernetes.io/hostname",
            "whenUnsatisfiable": "ScheduleAnyway",
            "labelSelector": {"matchLabels": spec["selector"]["matchLabels"]},
        }])
        pdbs = [doc for doc in documents if doc.get("kind") == "PodDisruptionBudget"]
        self.assertEqual(len(pdbs), 1)
        self.assertEqual(pdbs[0]["metadata"]["name"], "web-api-blue")
        self.assertEqual(pdbs[0]["spec"]["minAvailable"], 1)
        self.assertEqual(pdbs[0]["spec"]["selector"], {"matchLabels": spec["selector"]["matchLabels"]})

    def test_cutover_preserves_the_candidate_replica_count(self):
        cutover = (ROOT / "scripts/ci/deploy-cutover.py").read_text()
        self.assertIn("f'color.{self.target}.replicas': e.get('WEB_REPLICAS', '2')", cutover)

    def test_candidate_uses_two_replicas_and_kind_keeps_its_capacity_budget(self):
        deploy = (ROOT / "scripts/ci/deploy-inactive-colour.sh").read_text()
        self.assertIn('color.$TARGET.replicas=${WEB_REPLICAS:-2}', deploy)
        kind_documents = render("infra/k8s/charts/er-platform/values-kind.yaml")
        blue = next(doc for doc in kind_documents if doc.get("kind") == "Deployment" and doc["metadata"]["name"] == "web-api-blue")
        self.assertEqual(blue["spec"]["replicas"], 1)


if __name__ == "__main__":
    unittest.main()
