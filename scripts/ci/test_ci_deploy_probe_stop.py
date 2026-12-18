"""Probe verdict collection across pod retirement and disappearance."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]


class DeployProbeStopTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.bin = self.root / 'bin'
        self.bin.mkdir()
        self.commands = self.root / 'commands'
        kubectl = self.bin / 'kubectl'
        kubectl.write_text("""#!/usr/bin/env bash
printf '%s\\n' "$*" >> "$MOCK_COMMANDS"
case "$*" in
  *"get pods -l job-name=er-deploy-probe-contract"*)
    [ "${MOCK_MODE:-}" != missing-after-settle ] && printf 'probe-pod\\n' ;;
  *"get pods -l app.kubernetes.io/name=web-api"*) ;;
  *"exec probe-pod -c probe -- touch /work/stop"*) ;;
  *"exec probe-pod -c probe -- node -e"*)
    if [[ "$*" == *assistant-arm* ]]; then printf '1\\n'; else printf '2026-12-18T00:00:00.000Z flip-back\\n'; fi ;;
  *"exec probe-pod -c probe -- test -f /work/assistant-ready-1"*) ;;
  *"get pod probe-pod"*)
    if [ "${MOCK_MODE:-}" = missing-during-drain ]; then exit 1; fi
    printf 'Succeeded\\n' ;;
  *"logs probe-pod -c probe"*) printf 'PROBE_VERDICT %s\\n' "$MOCK_VERDICT" ;;
  *"delete configmap"* | *"delete job"*) ;;
  *) printf 'unexpected kubectl: %s\\n' "$*" >&2; exit 1 ;;
esac
""")
        kubectl.chmod(0o755)
        gh = self.bin / 'gh'
        gh.write_text('#!/bin/sh\nprintf \'CLOSED\\n\'\n')
        gh.chmod(0o755)
        self.env = dict(
            os.environ,
            PATH=f'{self.bin}:{os.environ["PATH"]}',
            CI_NAMESPACE='ci', PROBE_ID='contract', RETIRED_COLOUR='blue',
            SETTLE_SECONDS='0', STOP_TIMEOUT='30', DEPLOY_ENV='dev',
            MOCK_COMMANDS=str(self.commands),
            MOCK_VERDICT=json.dumps({
                'outcome': 'pass', 'reason': 'flip marked, no failures', 'crossed': True,
                'window': {'start': '2026-12-18T00:00:00Z', 'end': '2026-12-18T00:01:00Z', 'seconds': 60},
                'marks': [{'t': '2026-12-18T00:00:30Z', 'name': 'flip'}],
                'builds': [{'id': 'one', 'first': '2026-12-18T00:00:00Z', 'last': '2026-12-18T00:01:00Z', 'documents': 2}],
                'streams': [], 'runs': [], 'assistantStreams': [], 'tally': {}, 'failures': [],
                'failuresTruncated': 0, 'failureGroups': [], 'streamSpannedFlip': False,
                'runSpannedFlip': False, 'assistantSpannedFlip': False,
                'keyRole': 'admin', 'keyRevoked': True,
            }),
            GITHUB_STEP_SUMMARY=str(self.root / 'summary'),
        )

    def stop(self, mode):
        return subprocess.run(
            ['bash', str(ROOT / 'scripts/ci/deploy-probe.sh'), 'stop'],
            cwd=ROOT, env={**self.env, 'MOCK_MODE': mode}, capture_output=True, text=True, check=False,
        )

    def test_pod_is_resolved_after_the_retirement_wait(self):
        result = self.stop('replacement-ready')
        self.assertEqual(result.returncode, 0, result.stderr)
        commands = self.commands.read_text().splitlines()
        retired = next(i for i, line in enumerate(commands) if 'get pods -l app.kubernetes.io/name=web-api' in line)
        discovered = next(i for i, line in enumerate(commands) if 'get pods -l job-name=er-deploy-probe-contract' in line)
        self.assertGreater(discovered, retired)
        self.assertIn('Deploy probe: pass', result.stdout)

    def test_missing_pod_after_settle_is_an_incomplete_verdict(self):
        result = self.stop('missing-after-settle')
        self.assertEqual(result.returncode, 2)
        self.assertIn('after the retirement wait', result.stderr)
        self.assertNotIn('could not signal', result.stderr)

    def test_pod_disappearing_during_drain_fails_closed(self):
        result = self.stop('missing-during-drain')
        self.assertEqual(result.returncode, 2)
        self.assertIn('disappeared during the drain', result.stderr)
        self.assertIn('verdict is unavailable', result.stderr)

    def test_flip_mark_waits_for_the_armed_assistant_response(self):
        result = subprocess.run(
            ['bash', str(ROOT / 'scripts/ci/deploy-probe.sh'), 'mark', 'flip-back'],
            cwd=ROOT, env={**self.env, 'ASSISTANT_STREAM': 'on'}, capture_output=True, text=True, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        commands = self.commands.read_text()
        self.assertLess(commands.index('assistant-arm'), commands.index('assistant-ready-1'))
        self.assertLess(commands.index('assistant-ready-1'), commands.rindex('flip-back'))


if __name__ == '__main__':
    unittest.main()
