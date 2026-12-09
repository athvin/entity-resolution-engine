"""Capture Deployments from the installed Helm release without reserializing them."""

import json
from pathlib import Path
import subprocess
import sys


def extract_deployments(manifest, namespace, colors):
    import yaml

    names = {f'web-api-{color}': color for color in colors}
    deployments = {}
    try:
        for node in yaml.compose_all(manifest, Loader=yaml.SafeLoader):
            document = manifest[node.start_mark.index:node.end_mark.index].rstrip()
            resource = yaml.safe_load(document)
            if not isinstance(resource, dict) or resource.get('kind') != 'Deployment':
                continue
            metadata = resource.get('metadata', {})
            name = metadata.get('name')
            if name not in names:
                continue
            color = names[name]
            if color in deployments or metadata.get('namespace') != namespace:
                raise ValueError(f'expected one Deployment {namespace}/{name}')
            deployments[color] = document + '\n'
    except yaml.YAMLError:
        raise ValueError('cannot parse the installed Helm manifest') from None

    if missing := sorted(set(names.values()) - deployments.keys()):
        raise ValueError(f'installed Helm release is missing Deployments for {", ".join(missing)}')
    return deployments


def capture_deployments(namespace, colors):
    history = subprocess.check_output(
        ['helm', 'history', 'er-platform', '--namespace', namespace, '-o', 'json'],
        text=True, timeout=60,
    )
    deployed = [release['revision'] for release in json.loads(history)
                if release['status'] == 'deployed']
    if len(deployed) != 1:
        raise ValueError(f'expected one deployed Helm revision in {namespace}')
    manifest = subprocess.check_output(
        ['helm', 'get', 'manifest', 'er-platform', '--namespace', namespace,
         '--revision', str(deployed[0])],
        text=True, timeout=60,
    )
    return extract_deployments(manifest, namespace, colors)


if __name__ == '__main__':
    namespace, color, destination = sys.argv[1:]
    Path(destination).write_text(capture_deployments(namespace, (color,))[color], encoding='utf-8')
