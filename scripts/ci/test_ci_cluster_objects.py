from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]


class ClusterObjectsTest(unittest.TestCase):
    def test_reloader_is_pinned_and_scoped_to_the_application_namespace(self):
        script = (ROOT / "scripts/cluster_objects.sh").read_text()
        values = (ROOT / "infra/k8s/secrets/reloader-values.yaml").read_text()
        self.assertIn("RELOADER_CHART_VERSION=2.2.21", script)
        self.assertIn("upgrade --install reloader", script)
        self.assertIn("stakater/reloader", script)
        self.assertIn("reloader.namespaces={$WATCH_NAMESPACE}", script)
        self.assertIn("watchGlobally: false", values)
        self.assertIn("readOnlyRootFilesystem: true", values)
        self.assertLess(script.index("upgrade --install reloader"), script.index("SURFACES=("))


if __name__ == "__main__":
    unittest.main()
