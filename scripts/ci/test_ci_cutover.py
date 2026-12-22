"""Cutover failure injection, without AWS credentials or a Kubernetes cluster."""
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('cutover', Path(__file__).with_name('deploy-cutover.py'))
cutover = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cutover)


class CutoverTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.env = dict(CI_NAMESPACE='app', LIVE='blue', TARGET='green', DEPLOY_ENV='prod',
                        TARGET_GROUP_ARN='arn:test', PUBLIC_HEALTH_URL='https://test.invalid/api/healthz',
                        NEW_API='sha256:newapi', LIVE_API='sha256:oldapi', NEW_WEB='sha256:newweb',
                        NEW_WORKSPACE_ASSETS='sha256:newassets',
                        FS='fs-test', AP='fsap-test', BROWSER_AP='fsap-web',
                        GITHUB_STEP_SUMMARY=str(Path(self.tmp.name) / 'summary'))
        self.manifests = {'blue': 'old deployment\n', 'green': 'candidate deployment\n'}
        capture = patch.object(cutover, 'capture_deployments', return_value=self.manifests)
        self.capture = capture.start()
        self.addCleanup(capture.stop)
        self.gate = self.prepared_gate(self.env)

    def prepared_gate(self, env):
        gate = cutover.Cutover(env)
        gate.frozen_deployments = self.manifests
        return gate

    def test_unrelated_healthy_target_does_not_admit_replacement(self):
        with patch.object(self.gate, 'targets', return_value={'old': 'healthy'}), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 301]):
            with self.assertRaisesRegex(RuntimeError, 'did not become healthy'):
                self.gate.wait_healthy({'old', 'replacement'})

    def test_waits_for_initial_target_registration(self):
        with patch.object(self.gate, 'targets', side_effect=[
                {'old': 'healthy', 'new': 'initial'}, {'old': 'healthy', 'new': 'healthy'}]), \
             patch.object(cutover.time, 'sleep') as sleep:
            self.gate.wait_healthy({'old', 'new'})
            sleep.assert_called_once_with(5)

    def test_draining_target_allows_application_connections_to_finish(self):
        with patch.object(self.gate, 'targets', return_value={'old': 'draining'}):
            self.gate.wait_for_deregistration({'old'})

    def test_healthy_old_target_prevents_retirement(self):
        with patch.object(self.gate, 'targets', return_value={'old': 'healthy'}), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 301]):
            with self.assertRaisesRegex(RuntimeError, 'retain old pods'):
                self.gate.wait_for_deregistration({'old'})

    def test_http_failure_and_generic_200_are_not_readiness(self):
        for response in ['{}\n200', '{"ready":false,"upstream":"ok"}\n200',
                         '{"ready":true,"upstream":"unavailable"}\n200',
                         '{"ready":true,"upstream":"ok"}\n302']:
            with self.subTest(response=response), patch.object(cutover, 'command', return_value=response):
                with self.assertRaises(RuntimeError):
                    self.gate.public_ready()
        with patch.object(cutover, 'command', side_effect=subprocess.CalledProcessError(22, 'curl')):
            with self.assertRaises(subprocess.CalledProcessError):
                self.gate.public_ready()

    def test_unready_and_terminating_pods_rejected(self):
        for pod in [dict(metadata={}, status=dict(phase='Running', podIP='new', conditions=[])),
                    dict(metadata=dict(deletionTimestamp='now'), status=dict(
                        phase='Running', podIP='new', conditions=[dict(type='Ready', status='True')]))]:
            with self.subTest(pod=pod), patch.object(self.gate, 'kube', return_value={'items': [pod]}):
                with self.assertRaises(RuntimeError):
                    self.gate.pod_ips('green')

    def test_draining_pods_do_not_block_ready_replacement_ips(self):
        ready = dict(metadata={}, status=dict(
            phase='Running', podIP='new',
            conditions=[dict(type='Ready', status='True')]))
        draining = dict(metadata=dict(deletionTimestamp='now'), status=dict(
            phase='Running', podIP='old',
            conditions=[dict(type='Ready', status='True')]))
        with patch.object(self.gate, 'kube', return_value={'items': [ready, draining]}):
            self.assertEqual(self.gate.pod_ips('green'), {'new'})

    def test_failed_public_check_restores_old_colour_and_fails_release(self):
        operations = []
        with patch.object(self.gate, 'pod_ips', side_effect=[{'old'}, {'new'}]), \
             patch.object(self.gate, 'wait_healthy', side_effect=lambda ips, previous: operations.append(('healthy', ips))), \
             patch.object(self.gate, 'public_ready'), \
             patch.object(self.gate, 'upgrade', side_effect=lambda c, overlap=False: operations.append((c, overlap))), \
             patch.object(self.gate, 'selected_color', side_effect=['green', 'blue']), \
             patch.object(self.gate, 'verify_public', side_effect=RuntimeError('public 503')), \
             patch.object(self.gate, 'wait_for_deregistration') as drain:
            with self.assertRaisesRegex(RuntimeError, 'public 503'):
                self.gate.execute()
        self.assertEqual(operations, [('healthy', {'old'}), ('blue', True),
                                     ('healthy', {'old', 'new'}), ('green', False),
                                     ('blue', True), ('healthy', {'old'}), ('blue', False)])
        drain.assert_not_called()
        self.assertFalse(Path(self.env['GITHUB_STEP_SUMMARY']).exists())

    def test_permission_failure_does_not_change_selectors(self):
        with patch.object(self.gate, 'pod_ips', side_effect=[{'old'}, {'new'}]), \
             patch.object(self.gate, 'targets', side_effect=subprocess.CalledProcessError(1, 'aws')), \
             patch.object(self.gate, 'upgrade') as upgrade:
            with self.assertRaises(subprocess.CalledProcessError):
                self.gate.execute()
            upgrade.assert_not_called()

    def test_public_window_rechecks_target_health_and_http(self):
        with patch.object(self.gate, 'targets', return_value={'new': 'healthy'}) as health, \
             patch.object(self.gate, 'public_ready') as public, \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 0, 90, 180]), \
             patch.object(cutover.time, 'sleep'):
            self.gate.verify_public({'new'})
        self.assertEqual(health.call_count, 3)
        self.assertEqual(public.call_count, 3)

    def test_a_lost_target_is_named_with_its_state_and_reason(self):
        def health(*targets):
            return json.dumps({'TargetHealthDescriptions': [
                {'Target': {'Id': ip, 'Port': 3000}, 'TargetHealth': state} for ip, state in targets]})

        failing = {'State': 'unhealthy', 'Reason': 'Target.Timeout', 'Description': 'Request timed out'}
        for targets, message in (
                ([('kept', {'State': 'healthy'}), ('lost', failing)],
                 r'lost health after cutover: lost:3000 is unhealthy \(Target.Timeout Request timed out\)$'),
                ([('kept', {'State': 'healthy'})],
                 r'lost health after cutover: lost:3000 is no longer registered$')):
            with self.subTest(message=message), patch.object(cutover, 'command', return_value=health(*targets)):
                with self.assertRaisesRegex(RuntimeError, message):
                    self.gate.verify_public({'kept', 'lost'})

    def failed_cutover(self, read):
        """Fail a cutover after the flip; return (operations in order, printed text)."""
        operations, printed = [], []

        def answer(*args):
            operations.append('read')
            return read(args)

        with patch.object(self.gate, 'pod_ips', side_effect=[{'old'}, {'new'}]), \
             patch.object(self.gate, 'wait_healthy'), patch.object(self.gate, 'public_ready'), \
             patch.object(self.gate, 'upgrade', side_effect=lambda c, overlap=False: operations.append((c, overlap))), \
             patch.object(self.gate, 'selected_color', side_effect=['green', 'blue']), \
             patch.object(self.gate, 'verify_public', side_effect=RuntimeError('lost health')), \
             patch.object(self.gate, 'read', side_effect=answer), \
             patch('builtins.print', side_effect=lambda *a, **k: printed.append(' '.join(map(str, a)))):
            with self.assertRaisesRegex(RuntimeError, 'lost health'):
                self.gate.execute()
        return operations, '\n'.join(printed)

    def test_a_failed_cutover_reports_the_pods_and_events_after_rolling_back(self):
        def event(kind, name, reason, message, at):
            return dict(involvedObject=dict(kind=kind, name=name), reason=reason, message=message, lastTimestamp=at)

        def read(args):
            if 'pods' in args:
                return [dict(metadata=dict(name='web-api-green-1', deletionTimestamp='16:40'), spec=dict(nodeName='n1'),
                             status=dict(phase='Running', podIP='new', containerStatuses=[dict(
                                 name='er-web', ready=False, restartCount=1, lastState=dict(terminated=dict(
                                     exitCode=137, reason='OOMKilled', finishedAt='16:39')))])),
                        dict(metadata=dict(name='web-api-blue-1'), status={})]
            if '--all-namespaces' in args:
                return [event('Node', 'n1', 'Underutilized', 'first\n::error::second', '16:39'),
                        event('Pod', 'elsewhere', 'Pulled', 'other namespace', '16:39')]
            return [event('Pod', 'web-api-green-1', 'Evicted', 'Evicted pod: Underutilized', '16:40'),
                    event('Pod', 'web-api-green-1', 'Started', 'started', '16:30'),
                    event('Pod', 'web-api-blue-1', 'Pulled', 'old colour', '16:40')]

        operations, text = self.failed_cutover(read)
        self.assertEqual(operations, [('blue', True), ('green', False), ('blue', True), ('blue', False),
                                      'read', 'read', 'read'])
        self.assertIn('web-api-green-1 | ip=new | node=n1 | phase=Running | deleting since 16:40 | '
                      'er-web: ready=False restarts=1 last exit=137 OOMKilled at 16:39', text)
        self.assertLess(text.index('Started: started'), text.index('Evicted: Evicted pod: Underutilized'))
        # A message spanning lines must not be able to start a workflow command.
        self.assertIn('Node/n1 Underutilized: first ::error::second', text)
        for unrelated in ('web-api-blue-1', 'elsewhere'):
            self.assertNotIn(unrelated, text)

    def test_unreadable_diagnostics_do_not_change_the_failure_or_the_rollback(self):
        def read(args):
            raise subprocess.TimeoutExpired('kubectl', 30)

        operations, text = self.failed_cutover(read)
        self.assertEqual(operations[:4], [('blue', True), ('green', False), ('blue', True), ('blue', False)])
        self.assertEqual(text.count('not available: TimeoutExpired'), 3)

    def test_success_requires_public_verification_then_drain(self):
        events = []
        with patch.object(self.gate, 'pod_ips', side_effect=[{'old'}, {'new'}]), \
             patch.object(self.gate, 'wait_healthy'), patch.object(self.gate, 'public_ready'), \
             patch.object(self.gate, 'upgrade'), patch.object(self.gate, 'selected_color', return_value='green'), \
             patch.object(self.gate, 'verify_public', side_effect=lambda ips: events.append(('public', ips))), \
             patch.object(self.gate, 'wait_for_deregistration', side_effect=lambda ips: events.append(('drained', ips))):
            self.gate.execute()
        self.assertEqual(events, [('public', {'new'}), ('drained', {'old'})])
        self.assertIn('can now be retired', Path(self.env['GITHUB_STEP_SUMMARY']).read_text())

    def test_selector_upgrades_keep_both_manifests_and_skip_repeat_hooks(self):
        def verify_manifests(args):
            snapshots = {
                key.split('.')[1]: Path(path).read_text()
                for flag, argument in zip(args, args[1:]) if flag == '--set-file'
                for key, path in (argument.split('=', 1),)
            }
            self.assertEqual(snapshots, self.manifests)
            self.assertIn('--no-hooks', args)
            self.assertIn('color.green.workspaceAssets.digest=sha256:newassets', args)
            return 'upgraded'

        with patch.object(cutover, 'command', side_effect=verify_manifests) as run:
            self.gate.upgrade('blue', overlap=True)
            self.gate.upgrade('green')
            self.gate.upgrade('blue')
        overlap, flip, rollback = (call.args[0] for call in run.call_args_list)
        self.assertIn('edge.overlap=true', overlap)
        self.assertIn('color.active=green', flip)
        self.assertIn('color.active=blue', rollback)
        for call in (overlap, flip, rollback):
            self.assertIn('images.migrator.digest=sha256:newapi', call)
        self.assertIn('images.api.digest=sha256:oldapi', overlap)
        self.assertIn('images.api.digest=sha256:newapi', flip)
        self.assertIn('images.api.digest=sha256:oldapi', rollback)

    def test_empty_retention_uses_an_empty_json_list(self):
        with patch.object(cutover, 'command', return_value='upgraded') as run:
            self.gate.upgrade('green')
        args = run.call_args.args[0]
        self.assertIn('--set-json', args)
        self.assertIn('executor.retainedDigests=[]', args)
        self.assertNotIn('executor.retainedDigests={}', args)

        with patch.object(cutover, 'command', return_value='upgraded') as run:
            self.prepared_gate({**self.env, 'RETAINED_DIGESTS': 'sha256:oldapi'}).upgrade('green')
        self.assertIn('executor.retainedDigests={sha256:oldapi}', run.call_args.args[0])

    def test_missing_staged_manifest_prevents_any_selector_upgrade(self):
        self.capture.side_effect = ValueError('missing staged Deployment')
        gate = self.dev_gate()
        with patch.object(gate, 'upgrade') as upgrade:
            with self.assertRaisesRegex(ValueError, 'missing staged Deployment'):
                gate.execute()
        self.capture.assert_called_once_with('app', ('blue', 'green'))
        upgrade.assert_not_called()

    def test_the_cutover_keeps_what_the_colour_deploy_enabled(self):
        # The cutover is a full `--set` upgrade, not --reuse-values: a value the
        # colour deploy set and this omits is reset to the chart default.
        with patch.object(cutover, 'command', return_value='upgraded') as run:
            self.prepared_gate({**self.env, 'COST_ROLL': 'true'}).upgrade('green')
        self.assertIn('costRoll.enabled=true', run.call_args.args[0])
        with patch.object(cutover, 'command', return_value='upgraded') as run:
            self.gate.upgrade('green')
        self.assertNotIn('costRoll.enabled=true', run.call_args.args[0])

    def dev_gate(self, **extra):
        env = {k: v for k, v in self.env.items() if k not in ('TARGET_GROUP_ARN', 'PUBLIC_HEALTH_URL', 'DEPLOY_ENV')}
        return self.prepared_gate({**env, **extra})

    def test_the_flip_is_marked_on_the_deploy_probe_just_before_the_selector_moves(self):
        # #1578: the probe places each failure in its phase by these marks, so
        # `flip` must sit at the selector change, not at the step's start.
        gate, events = self.dev_gate(DEPLOY_PROBE_ID='gh-1-1'), []
        with patch.object(cutover.subprocess, 'run', side_effect=lambda a, **k: events.append(('mark', a[-1]))), \
             patch.object(gate, 'upgrade', side_effect=lambda c, overlap=False: events.append(('upgrade', c))), \
             patch.object(gate, 'selected_color', return_value='green'):
            gate.execute()
        self.assertEqual(events, [('mark', 'flip'), ('upgrade', 'green')])

    def test_a_drill_can_name_the_forward_mark_without_changing_cutover_order(self):
        gate, events = self.dev_gate(DEPLOY_PROBE_ID='gh-1-1', PROBE_FLIP_MARK='flip-restored'), []
        with patch.object(cutover.subprocess, 'run', side_effect=lambda a, **k: events.append(('mark', a[-1]))), \
             patch.object(gate, 'upgrade', side_effect=lambda c, overlap=False: events.append(('upgrade', c))), \
             patch.object(gate, 'selected_color', return_value='green'):
            gate.execute()
        self.assertEqual(events, [('mark', 'flip-restored'), ('upgrade', 'green')])

    def test_a_restored_colour_is_marked_as_a_flip_back(self):
        gate, events = self.dev_gate(DEPLOY_PROBE_ID='gh-1-1'), []
        with patch.object(cutover.subprocess, 'run', side_effect=lambda a, **k: events.append(('mark', a[-1]))), \
             patch.object(gate, 'diagnose'), \
             patch.object(gate, 'upgrade', side_effect=lambda c, overlap=False: events.append(('upgrade', c))), \
             patch.object(gate, 'selected_color', side_effect=['blue', 'blue']):
            with self.assertRaisesRegex(RuntimeError, 'did not select'):
                gate.execute()
        self.assertEqual(events, [('mark', 'flip'), ('upgrade', 'green'), ('mark', 'flip-back'), ('upgrade', 'blue')])

    def test_no_probe_means_no_mark_and_a_failed_mark_never_fails_the_cutover(self):
        gate = self.dev_gate()
        with patch.object(cutover.subprocess, 'run') as run, patch.object(gate, 'upgrade'), \
             patch.object(gate, 'selected_color', return_value='green'):
            gate.execute()
        run.assert_not_called()
        gate = self.dev_gate(DEPLOY_PROBE_ID='gh-1-1')
        with patch.object(cutover.subprocess, 'run', side_effect=subprocess.TimeoutExpired('bash', 60)), \
             patch.object(gate, 'upgrade') as upgrade, patch.object(gate, 'selected_color', return_value='green'):
            gate.execute()
        upgrade.assert_called_once_with('green')

    def customer_gate(self, **extra):
        return self.prepared_gate({**self.env, 'CUSTOMER_TARGET_GROUP_ARN': 'arn:customer',
                                   'PUBLIC_CUSTOMER_PROBE_URL': 'https://api.test.invalid/v1/orgs/probe/usage',
                                   **extra})

    def test_dev_listener_survives_the_flip_without_an_edge_target_group(self):
        gate = self.dev_gate(LIVE_CUSTOMER='true', LIVE_BROWSER='true')
        with patch.object(cutover, 'command', return_value='ok') as run:
            gate.upgrade('green')
        args = run.call_args.args[0]
        self.assertIn('color.green.customerApi=true', args)
        self.assertIn('color.blue.customerApi=true', args)
        self.assertIn('efs.browserAssetsAccessPointId=fsap-web', args)
        self.assertIn('color.green.browserApp=true', args)
        self.assertIn('color.blue.browserApp=true', args)
        self.assertFalse(any('TargetGroupArn=' in arg for arg in args))

    def test_first_customer_rollout_requires_new_rust_listener_and_preserves_old_web_target(self):
        gate = self.customer_gate()
        def states(group, port):
            return {('arn:test', 3000): {'old': 'healthy', 'new': 'healthy'},
                    ('arn:customer', 8001): {'new': 'healthy'}}[group, port]
        with patch.object(gate, 'targets', side_effect=states):
            gate.wait_for_colours({'old'}, {'new'})
        with patch.object(cutover, 'command', return_value='ok') as run:
            gate.upgrade('blue', overlap=True)
        args = run.call_args.args[0]
        self.assertIn('edge.customerTargetGroupArn=arn:customer', args)
        self.assertIn('color.green.customerApi=true', args)
        self.assertNotIn('color.blue.customerApi=true', args)
        self.assertNotIn('color.blue.browserApp=true', args)

        gate = self.customer_gate(LIVE_CUSTOMER='true')
        with patch.object(gate, 'targets', side_effect=states), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 301]):
            with self.assertRaisesRegex(RuntimeError, 'healthy ALB targets'):
                gate.wait_for_colours({'old'}, {'new'})

    def test_browser_and_customer_can_be_introduced_in_different_releases(self):
        gate = self.customer_gate(BROWSER_TARGET_GROUP_ARN='arn:browser', LIVE_CUSTOMER='true')
        def states(group, port):
            return {('arn:test', 3000): {'old': 'healthy', 'new': 'healthy'},
                    ('arn:customer', 8001): {'old': 'healthy', 'new': 'healthy'},
                    ('arn:browser', 8002): {'new': 'healthy'}}[group, port]
        with patch.object(gate, 'targets', side_effect=states):
            gate.wait_for_colours({'old'}, {'new'})
        with patch.object(cutover, 'command', return_value='ok') as run:
            gate.upgrade('blue', overlap=True)
        self.assertIn('edge.browserTargetGroupArn=arn:browser', run.call_args.args[0])
        gate.live_browser = True
        with patch.object(gate, 'targets', side_effect=states), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 301]):
            with self.assertRaisesRegex(RuntimeError, 'healthy ALB targets'):
                gate.wait_for_colours({'old'}, {'new'})

    def test_unhealthy_browser_target_restores_live_colour_and_keeps_both_pods(self):
        gate = self.customer_gate(BROWSER_TARGET_GROUP_ARN='arn:browser', LIVE_BROWSER='true')
        def states(group, port):
            return {'old': 'healthy', 'new': 'unhealthy' if port == 8002 else 'healthy'}
        with patch.object(gate, 'pod_ips', side_effect=[{'old'}, {'new'}]), \
             patch.object(gate, 'targets', side_effect=states), \
             patch.object(gate, 'public_ready'), patch.object(gate, 'upgrade') as upgrade, \
             patch.object(gate, 'selected_color', return_value='blue'), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 0, 301, 302]):
            with self.assertRaisesRegex(RuntimeError, 'healthy ALB targets'):
                gate.execute()
        upgrade.assert_called_with('blue')
        self.assertFalse(Path(self.env['GITHUB_STEP_SUMMARY']).exists())

    def test_healthy_browser_target_keeps_the_retiring_pod(self):
        gate = self.customer_gate(BROWSER_TARGET_GROUP_ARN='arn:browser')
        def states(group, port):
            return {'old': 'healthy'} if port == 8002 else {}
        with patch.object(gate, 'targets', side_effect=states), \
             patch.object(cutover.time, 'monotonic', side_effect=[0, 301]):
            with self.assertRaisesRegex(RuntimeError, 'still serving new requests'):
                gate.wait_for_deregistration({'old'})

    def test_draining_customer_group_allows_application_connections_to_finish(self):
        gate = self.customer_gate(LIVE_CUSTOMER='true')
        with patch.object(gate, 'targets', side_effect=[{}, {'old': 'draining'}]):
            gate.wait_for_deregistration({'old'})

    def test_customer_hostname_must_serve_the_published_operation(self):
        gate = self.customer_gate()
        ready = '{"ready":true,"upstream":"ok"}\n200'
        for response in ('{}\n404', '{"detail":"unknown"}\n401', '<html/>\n200'):
            with self.subTest(response=response), patch.object(cutover, 'command', side_effect=[ready, response]):
                with self.assertRaisesRegex(RuntimeError, 'credential challenge'):
                    gate.public_ready()
        with patch.object(cutover, 'command', side_effect=[
            ready, '{"detail":"an API key is required: send Authorization: Bearer <key>"}\n401',
        ]):
            gate.public_ready()

    def test_prod_cannot_silently_skip_edge_verification(self):
        for key in ['TARGET_GROUP_ARN', 'PUBLIC_HEALTH_URL']:
            with self.subTest(key=key), self.assertRaises(ValueError):
                cutover.Cutover({**self.env, key: ''})


if __name__ == '__main__':
    unittest.main()
