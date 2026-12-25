"""Production flip-back orchestration, with the cutover itself mocked."""
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('flipback', Path(__file__).with_name('deploy-flipback.py'))
flipback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(flipback)


class FlipbackTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.evidence = Path(self.tmp.name) / 'evidence.json'
        self.summary = Path(self.tmp.name) / 'summary.md'
        self.env = dict(
            CI_NAMESPACE='app', LIVE='blue', TARGET='green',
            LIVE_API='sha256:oldapi', LIVE_WEB='sha256:oldweb',
            LIVE_WORKSPACE_ASSETS='sha256:oldassets',
            NEW_API='sha256:newapi', NEW_WEB='sha256:newweb',
            NEW_WORKSPACE_ASSETS='sha256:newassets',
            FLIPBACK_EVIDENCE=str(self.evidence), GITHUB_STEP_SUMMARY=str(self.summary),
        )
        self.active = 'green'
        self.calls = []

    def runner(self, args, env=None):
        self.calls.append((args, env))
        if args[:2] == ['bash', 'scripts/ci/deploy-cutover.sh']:
            self.active = env['TARGET']
            return subprocess.CompletedProcess(args, 0, stdout='', stderr='')
        if 'svc' in args:
            return subprocess.CompletedProcess(args, 0, stdout=self.active + '\n', stderr='')
        if 'er-dispatcher' in args:
            release = 'new' if self.active == 'green' else 'old'
            return subprocess.CompletedProcess(args, 0, stdout=f'repository/er-api@sha256:{release}api', stderr='')
        raise AssertionError(args)

    def test_restores_old_release_then_candidate_and_verifies_dispatcher(self):
        result = flipback.Drill(self.env, runner=self.runner).execute()
        cutovers = [env for args, env in self.calls if args[:2] == ['bash', 'scripts/ci/deploy-cutover.sh']]
        self.assertEqual(len(cutovers), 2)
        self.assertEqual((cutovers[0]['LIVE'], cutovers[0]['TARGET']), ('green', 'blue'))
        self.assertEqual(cutovers[0]['LIVE_API'], 'sha256:newapi')
        self.assertEqual(cutovers[0]['NEW_API'], 'sha256:oldapi')
        self.assertEqual(cutovers[0]['NEW_WEB'], 'sha256:oldweb')
        self.assertEqual(cutovers[0]['NEW_WORKSPACE_ASSETS'], 'sha256:oldassets')
        self.assertEqual(cutovers[0]['PROBE_FLIP_MARK'], 'flip-back')
        self.assertEqual((cutovers[1]['LIVE'], cutovers[1]['TARGET']), ('blue', 'green'))
        self.assertEqual(cutovers[1]['LIVE_API'], 'sha256:oldapi')
        self.assertEqual(cutovers[1]['NEW_API'], 'sha256:newapi')
        self.assertEqual(cutovers[1]['NEW_WEB'], 'sha256:newweb')
        self.assertEqual(cutovers[1]['NEW_WORKSPACE_ASSETS'], 'sha256:newassets')
        self.assertEqual(cutovers[1]['PROBE_FLIP_MARK'], 'flip-restored')
        self.assertEqual(result['status'], 'passed')
        self.assertEqual(json.loads(self.evidence.read_text())['candidateRestored']['target'], 'green')
        self.assertIn('Flip-back drill passed', self.summary.read_text())

    def test_failure_is_recorded_and_never_attempts_the_final_forward_flip(self):
        def failed_cutover(args, env=None):
            if args[:2] == ['bash', 'scripts/ci/deploy-cutover.sh']:
                return subprocess.CompletedProcess(args, 1, stdout='', stderr='injected cutover failure')
            return self.runner(args, env=env)

        with self.assertRaisesRegex(RuntimeError, 'injected cutover failure'):
            flipback.Drill(self.env, runner=failed_cutover).execute()
        evidence = json.loads(self.evidence.read_text())
        self.assertEqual(evidence['status'], 'failed')
        self.assertNotIn('candidateRestored', evidence)
        self.assertFalse(self.summary.exists())

    def test_all_four_release_images_must_be_immutable(self):
        for key in ('LIVE_API', 'LIVE_WEB', 'LIVE_WORKSPACE_ASSETS', 'NEW_API', 'NEW_WEB', 'NEW_WORKSPACE_ASSETS'):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, 'pinned by digest'):
                flipback.Drill({**self.env, key: 'mutable-tag'}, runner=self.runner)

    def test_workflow_drills_before_retire_and_retains_evidence(self):
        workflow = (ROOT / '.github/workflows/deploy.yml').read_text()
        drill = workflow.index('Exercise a production flip-back')
        retire = workflow.index('Retire the old colour', drill)
        contract = workflow.index('Apply the post-retire schema contract', drill)
        self.assertLess(drill, retire)
        self.assertLess(retire, contract)
        self.assertIn('deploy-flipback-evidence-${{ github.run_id }}', workflow)
        self.assertIn("PROBE_KEY_ROLE: ${{ inputs.exercise_flipback && 'admin' || 'viewer' }}", workflow)
        self.assertIn("RUNS: ${{ inputs.exercise_flipback && 'on' || 'off' }}", workflow)


if __name__ == '__main__':
    unittest.main()
