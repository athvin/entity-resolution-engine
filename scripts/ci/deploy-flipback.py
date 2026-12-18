#!/usr/bin/env python3
"""Prove a live flip-back, then restore the candidate before retirement."""
import json
import os
from pathlib import Path
import subprocess
import sys


def command(args, env=None):
    return subprocess.run(args, text=True, capture_output=True, check=False, env=env)


class Drill:
    def __init__(self, env, runner=command):
        self.env = env
        self.runner = runner
        self.namespace = env['CI_NAMESPACE']
        self.original_live = env['LIVE']
        self.candidate = env['TARGET']
        if {self.original_live, self.candidate} != {'blue', 'green'}:
            raise ValueError('flip-back drill requires distinct blue/green colours')
        self.old = {
            'api': env['LIVE_API'],
            'web': env['LIVE_WEB'],
            'assets': env['LIVE_WORKSPACE_ASSETS'],
        }
        self.new = {
            'api': env['NEW_API'],
            'web': env['NEW_WEB'],
            'assets': env['NEW_WORKSPACE_ASSETS'],
        }
        for release in (self.old, self.new):
            for kind, digest in release.items():
                if not digest.startswith('sha256:'):
                    raise ValueError(f'{kind} rollback image must be pinned by digest')
        self.path = Path(env.get('FLIPBACK_EVIDENCE', '/tmp/deploy-flipback-evidence.json'))
        self.evidence = {
            'schemaVersion': 1,
            'status': 'started',
            'originalLive': self.original_live,
            'candidate': self.candidate,
            'oldImages': self.old,
            'newImages': self.new,
        }
        self.save()

    def save(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text(json.dumps(self.evidence, indent=2, sort_keys=True) + '\n')

    def run(self, args, env=None):
        result = self.runner(args, env=env)
        if result.returncode != 0:
            detail = result.stderr.strip() or result.stdout.strip() or f'exit {result.returncode}'
            raise RuntimeError(f'{args[0]} {args[1]} failed: {detail}')
        return result.stdout.strip()

    def active_colour(self):
        return self.run([
            'kubectl', '-n', self.namespace, 'get', 'svc', 'er-web',
            '-o', 'jsonpath={.spec.selector.er\\.dupezero\\.com/color}',
        ])

    def dispatcher_image(self):
        return self.run([
            'kubectl', '-n', self.namespace, 'get', 'deploy', 'er-dispatcher',
            '-o', 'jsonpath={.spec.template.spec.containers[?(@.name=="er-dispatcher")].image}',
        ])

    def cutover(self, live, target, live_release, target_release, mark):
        child = self.env.copy()
        child.update({
            'LIVE': live,
            'TARGET': target,
            'LIVE_API': live_release['api'],
            'NEW_API': target_release['api'],
            'NEW_WEB': target_release['web'],
            'NEW_WORKSPACE_ASSETS': target_release['assets'],
            'PROBE_FLIP_MARK': mark,
        })
        print(f'flip-back drill: {live} -> {target} ({mark})', flush=True)
        self.run(['bash', 'scripts/ci/deploy-cutover.sh'], env=child)
        if self.active_colour() != target:
            raise RuntimeError(f'{mark} did not leave {target} selected')
        image = self.dispatcher_image()
        if not image.endswith('@' + target_release['api']):
            raise RuntimeError(f'{mark} left dispatcher on {image}')
        return {'live': live, 'target': target, 'mark': mark, 'dispatcherImage': image}

    def execute(self):
        try:
            self.evidence['flipBack'] = self.cutover(
                self.candidate, self.original_live, self.new, self.old, 'flip-back',
            )
            self.save()
            self.evidence['candidateRestored'] = self.cutover(
                self.original_live, self.candidate, self.old, self.new, 'flip-restored',
            )
            self.evidence['status'] = 'passed'
            self.save()
        except Exception as error:
            self.evidence['status'] = 'failed'
            self.evidence['error'] = str(error)
            self.save()
            raise
        summary = self.env.get('GITHUB_STEP_SUMMARY')
        if summary:
            with Path(summary).open('a') as stream:
                stream.write(
                    f'### Flip-back drill passed\n\n'
                    f'`{self.candidate}` → `{self.original_live}` → `{self.candidate}`; '
                    'public health and dispatcher image verified in both directions. '
                    'The candidate is active and the original colour can now retire.\n',
                )
        print('flip-back drill passed; candidate restored and ready for normal retirement', flush=True)
        return self.evidence


def main():
    try:
        Drill(os.environ).execute()
    except Exception as error:
        print(f'::error::flip-back drill failed: {error}', file=sys.stderr)
        raise SystemExit(1) from error


if __name__ == '__main__':
    main()
