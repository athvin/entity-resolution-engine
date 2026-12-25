#!/usr/bin/env python3
"""Stage ALB registration before selecting the new colour and retiring the old.

Schema hooks and preview smoke already passed in the inactive-colour step.
Selector-only upgrades must not repeat tenant migrations during public cutover.
EKS remains the only owner of target registration.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from deploy_freeze import capture_deployments


# Enough to see why a pod left, without burying the error in a busy cluster's events.
EVENT_LIMIT = 40


def command(args, timeout=660):
    return subprocess.check_output(args, text=True, timeout=timeout).strip()


def one_line(value):
    """Cluster text on one line, so it can never start a workflow command."""
    return ' '.join(str(value or '').split())


def event_time(event):
    return ((event.get('series') or {}).get('lastObservedTime') or event.get('lastTimestamp')
            or event.get('eventTime') or event.get('metadata', {}).get('creationTimestamp') or '')


def describe_pod(pod):
    status, metadata = pod.get('status', {}), pod['metadata']
    parts = [metadata['name'], f"ip={status.get('podIP')}", f"node={pod.get('spec', {}).get('nodeName')}",
             f"phase={status.get('phase')}"]
    if metadata.get('deletionTimestamp'):
        parts.append(f"deleting since {metadata['deletionTimestamp']}")
    for container in status.get('containerStatuses', []):
        text = f"{container['name']}: ready={container.get('ready')} restarts={container.get('restartCount')}"
        last = (container.get('lastState') or {}).get('terminated')
        if last:
            text += f" last exit={last.get('exitCode')} {last.get('reason')} at {last.get('finishedAt')}"
        parts.append(text)
    return one_line(' | '.join(parts))


def describe_event(event):
    involved = event.get('involvedObject', {})
    return one_line(f"{event_time(event)} {involved.get('kind')}/{involved.get('name')} "
                    f"{event.get('reason')}: {event.get('message')}")


class Cutover:
    def __init__(self, env):
        self.env = env
        self.namespace = env['CI_NAMESPACE']
        self.live, self.target = env['LIVE'], env['TARGET']
        if {self.live, self.target} != {'blue', 'green'}:
            raise ValueError('cutover requires distinct blue/green colours')
        self.group = env.get('TARGET_GROUP_ARN', '')
        self.customer_group = env.get('CUSTOMER_TARGET_GROUP_ARN', '')
        self.browser_group = env.get('BROWSER_TARGET_GROUP_ARN', '')
        self.live_customer = env.get('LIVE_CUSTOMER') == 'true'
        self.live_browser = env.get('LIVE_BROWSER') == 'true'
        self.frozen_deployments = {}
        # The ALB's own explanation for each target that was not healthy when last read.
        self.target_reasons = {}
        self.customer_probe = env.get('PUBLIC_CUSTOMER_PROBE_URL', '')
        self.url = env.get('PUBLIC_HEALTH_URL', '')
        if self.customer_group and (not self.group or not self.customer_probe.startswith('https://')):
            raise ValueError('customer cutover requires the web group and an HTTPS customer probe')
        if self.browser_group and not self.group:
            raise ValueError('browser cutover requires the web target group')
        if env.get('DEPLOY_ENV') == 'prod' and not self.group:
            raise ValueError('production cutover requires the ALB target group')
        if self.group and not self.url.startswith('https://'):
            raise ValueError('ALB cutover requires an HTTPS PUBLIC_HEALTH_URL')

    def probe_mark(self, phase):
        """Mark a phase on the deploy probe (#1578), at the selector change itself.

        Only when deploy.yml launched one (DEPLOY_PROBE_ID), and never able to
        fail the cutover: deploy-probe.sh runs soft under deploy.yml and records
        a missed mark for its verdict step instead.
        """
        if not self.env.get('DEPLOY_PROBE_ID'):
            return
        try:
            subprocess.run(['bash', str(Path(__file__).with_name('deploy-probe.sh')), 'mark', phase],
                           check=False, timeout=60)
        except (OSError, subprocess.SubprocessError) as error:
            print(f'::warning::deploy probe mark {phase} not made: {error}', flush=True)

    def kube(self, *args):
        return json.loads(command(['kubectl', '-n', self.namespace, *args, '-o', 'json']))

    def pod_ips(self, color):
        pods = self.kube('get', 'pods', '-l',
                         'app.kubernetes.io/name=web-api,'
                         'app.kubernetes.io/instance=er-platform,'
                         f'er.dupezero.com/color={color}')['items']
        active = [p for p in pods if not p.get('metadata', {}).get('deletionTimestamp')]
        if not active or any(p['status'].get('phase') != 'Running' or
                             not any(c['type'] == 'Ready' and c['status'] == 'True'
                                     for c in p['status'].get('conditions', [])) or
                             not p['status'].get('podIP') for p in active):
            raise RuntimeError(f'{color} must have ready, non-terminating pods')
        return {p['status']['podIP'] for p in active}

    def targets(self, group, port):
        response = json.loads(command(['aws', 'elbv2', 'describe-target-health',
                                       '--target-group-arn', group, '--output', 'json']))
        states = {}
        for t in response['TargetHealthDescriptions']:
            if t['Target']['Port'] != port:
                continue
            ip, health = t['Target']['Id'], t['TargetHealth']
            states[ip] = health['State']
            self.target_reasons[port, ip] = one_line(
                f"{health.get('Reason', '')} {health.get('Description', '')}")
        return states

    def upgrade(self, active, overlap=False):
        e = self.env
        api = e['LIVE_API'] if active == self.live else e['NEW_API']
        if not api.startswith('sha256:'):
            raise ValueError('the active API image must be pinned by digest')
        values = {
            'developer': self.namespace, 'images.api.digest': api,
            'images.migrator.digest': e['NEW_API'],
            'images.web.digest': e['NEW_WEB'], 'efs.fileSystemId': e['FS'],
            'efs.browserAssetsAccessPointId': e['BROWSER_AP'],
            'efs.accessPointId': e['AP'], 'color.active': active,
            f'color.{self.target}.replicas': e.get('WEB_REPLICAS', '2'),
            f'color.{self.target}.customerApi': 'true',
            f'color.{self.target}.browserApp': 'true',
            f'color.{self.target}.workspaceAssets.digest': e['NEW_WORKSPACE_ASSETS'],
            'edge.overlap': str(overlap).lower(),
        }
        args = ['helm', 'upgrade', 'er-platform', 'infra/k8s/charts/er-platform',
                '--namespace', self.namespace, '--atomic', '--wait', '--timeout', '10m',
                '--no-hooks']
        if e.get('PLATFORM_VALUES'):
            args += ['-f', e['PLATFORM_VALUES']]
        if self.group:
            values['edge.targetGroupArn'] = self.group
        if self.customer_group:
            values['edge.customerTargetGroupArn'] = self.customer_group
        if self.browser_group:
            values['edge.browserTargetGroupArn'] = self.browser_group
        if self.live_browser:
            values[f'color.{self.live}.browserApp'] = 'true'
        if self.live_customer:
            values[f'color.{self.live}.customerApi'] = 'true'
        # Every value deploy-inactive-colour.sh sets must be set again here:
        # this upgrade is not --reuse-values, so a value it omits is reset to
        # the chart default. The cost roll-up CronJob (#667) was created by the
        # colour deploy and deleted by this upgrade 44s later.
        if e.get('COST_ROLL') == 'true':
            values['costRoll.enabled'] = 'true'

        for key, value in values.items():
            args += ['--set', f'{key}={value}']
        retained = e.get('RETAINED_DIGESTS', '')
        if retained:
            args += ['--set', f'executor.retainedDigests={{{retained}}}']
        else:
            args += ['--set-json', 'executor.retainedDigests=[]']
        with tempfile.TemporaryDirectory() as directory:
            for color in (self.live, self.target):
                path = Path(directory) / color
                path.write_text(self.frozen_deployments[color], encoding='utf-8')
                args += ['--set-file', f'color.{color}.frozenManifest={path}']
            print(command(args), flush=True)

    def health_checks(self, ips, previous=frozenset()):
        # A previously deployed pod can predate one listener while serving another.
        for group, port, live in ((self.group, 3000, True),
                                  (self.customer_group, 8001, self.live_customer),
                                  (self.browser_group, 8002, self.live_browser)):
            expected = ips if live else ips - previous
            if group and expected:
                yield port, self.targets(group, port), expected

    def wait_healthy(self, ips, previous=frozenset()):
        deadline = time.monotonic() + 300
        while True:
            checks = list(self.health_checks(ips, previous))
            if all(states.get(ip) == 'healthy'
                   for _, states, expected in checks for ip in expected):
                for port, _, expected in checks:
                    print(f'ALB reports {len(expected)} healthy pod targets on port {port}', flush=True)
                return
            if time.monotonic() >= deadline:
                raise RuntimeError('expected pod IPs did not become healthy ALB targets')
            time.sleep(5)

    def public_ready(self):
        # Reject errors and redirects; a generic edge 200 is not readiness.
        response = command(['curl', '--fail', '--silent', '--show-error',
                            '--max-time', '10', '--write-out', '\n%{http_code}', self.url])
        payload, _, status = response.rpartition('\n')
        if status != '200':
            raise RuntimeError('public readiness did not return HTTP 200')
        body = json.loads(payload)
        if body.get('ready') is not True or body.get('upstream') != 'ok':
            raise RuntimeError('public readiness response is not ready')
        if self.customer_group:
            response = command(['curl', '--silent', '--show-error', '--max-time', '10',
                                '--write-out', '\n%{http_code}', self.customer_probe])
            payload, _, status = response.rpartition('\n')
            if status != '401' or json.loads(payload).get('detail') != 'an API key is required: send Authorization: Bearer <key>':
                raise RuntimeError('public customer operation did not return its credential challenge')

    def verify_public(self, ips):
        deadline = time.monotonic() + 180
        while True:
            lost = [self.describe_target(port, ip, states.get(ip))
                    for port, states, expected in self.health_checks(ips)
                    for ip in sorted(expected) if states.get(ip) != 'healthy']
            if lost:
                raise RuntimeError('replacement ALB target lost health after cutover: ' + '; '.join(lost))
            self.public_ready()
            if time.monotonic() >= deadline:
                print('public readiness stayed healthy for three minutes', flush=True)
                return
            time.sleep(5)

    def describe_target(self, port, ip, state):
        if state is None:
            return f'{ip}:{port} is no longer registered'
        reason = self.target_reasons.get((port, ip))
        return f'{ip}:{port} is {state}' + (f' ({reason})' if reason else '')

    def diagnose(self):
        """Print the replacement pods and what the cluster did to them (#2132).

        A target leaves `healthy` when its pod fails and also when the pod is
        moved, for example by node consolidation. Only the cluster's events
        tell the two apart, and they expire within about an hour. This runs
        after the rollback so it never delays one, and never raises.
        """
        prefix = f'web-api-{self.target}-'

        def pods():
            items = self.read('-n', self.namespace, 'get', 'pods')
            return [describe_pod(p) for p in items if p['metadata']['name'].startswith(prefix)]

        def recent(events, wanted):
            chosen = sorted((e for e in events if wanted(e.get('involvedObject', {}))), key=event_time)
            return [describe_event(e) for e in chosen[-EVENT_LIMIT:]]

        def pod_events():
            return recent(self.read('-n', self.namespace, 'get', 'events'),
                          lambda o: str(o.get('name', '')).startswith(prefix))

        def node_events():
            return recent(self.read('get', 'events', '--all-namespaces'),
                          lambda o: o.get('kind') in ('Node', 'NodeClaim'))

        for title, lines in ((f'{self.target} pods', pods), (f'{self.target} pod events', pod_events),
                             ('node events', node_events)):
            print(f'::group::Cutover diagnostics: {title}', flush=True)
            try:
                print('\n'.join(lines()) or 'none', flush=True)
            except Exception as error:
                print(f'not available: {type(error).__name__}', flush=True)
            print('::endgroup::', flush=True)

    @staticmethod
    def read(*args):
        return json.loads(command(['kubectl', *args, '-o', 'json'], timeout=30))['items']

    def wait_for_deregistration(self, ips):
        deadline = time.monotonic() + 300
        while True:
            # Draining is the safe steady state for a long response: the ALB
            # sends no new work to these targets while their existing streams
            # finish. Retirement separately waits for the pod's connection
            # count to reach zero before it scales anything down.
            if all(states.get(ip) in (None, 'unused', 'draining')
                   for _, states, expected in self.health_checks(ips) for ip in expected):
                if self.browser_group:
                    print('ALB old targets stopped receiving new requests', flush=True)
                return
            if time.monotonic() >= deadline:
                raise RuntimeError('old targets are still serving new requests; retain old pods')
            time.sleep(5)

    def selected_color(self):
        return self.kube('get', 'svc', 'er-web')['spec']['selector'].get('er.dupezero.com/color')

    def wait_for_colours(self, old, new):
        self.wait_healthy(old | new, previous=old)

    def execute(self):
        old_ips = new_ips = set()
        if self.group:
            # Check permission and old health BEFORE any selector mutation.
            old_ips, new_ips = self.pod_ips(self.live), self.pod_ips(self.target)
            if old_ips & new_ips:
                raise RuntimeError('old and replacement pod IPs must be distinct')
            self.wait_for_colours(old_ips, set())
            self.public_ready()
        # Every selector upgrade, including rollback, uses the same two
        # Deployments from staging. Abort before changing any selector if
        # the installed release cannot provide both.
        self.frozen_deployments = capture_deployments(self.namespace, (self.live, self.target))
        try:
            if self.group:
                self.upgrade(self.live, overlap=True)
                self.wait_for_colours(old_ips, new_ips)
            self.probe_mark(self.env.get('PROBE_FLIP_MARK', 'flip'))
            self.upgrade(self.target)
            if self.selected_color() != self.target:
                raise RuntimeError('Service did not select the replacement colour')
            if self.group:
                self.verify_public(new_ips)
                self.wait_for_deregistration(old_ips)
        except Exception:
            print('::error::cutover verification failed; restoring the old colour', flush=True)
            try:
                if self.group:
                    self.upgrade(self.live, overlap=True)
                    self.wait_for_colours(old_ips, set())
                self.probe_mark('flip-back')
                self.upgrade(self.live)
                if self.selected_color() != self.live:
                    raise RuntimeError('rollback Service selector did not converge')
                if self.group:
                    self.public_ready()
                print('old colour restored; neither deployment was retired', flush=True)
            except Exception as rollback_error:
                print(f'::error::rollback needs operator attention: {type(rollback_error).__name__}',
                      flush=True)
            self.diagnose()
            raise
        print(f'traffic is verified on {self.target}; old targets stopped receiving new requests', flush=True)
        with Path(self.env['GITHUB_STEP_SUMMARY']).open('a') as summary:
            summary.write(f'### Cut over to `{self.target}`\n\n'
                          'Selector verified; ALB/public checks completed where configured.\n'
                          f'The `{self.live}` deployment can now be retired after its connections drain.\n')


if __name__ == '__main__':
    try:
        Cutover(os.environ).execute()
    except Exception as error:
        print(f'::error::cutover failed: {error}', file=sys.stderr)
        sys.exit(1)
