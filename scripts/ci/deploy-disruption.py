#!/usr/bin/env python3
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import time

NONCE_KEY = "ER_DEPLOY_PROBE_ROTATION"
SELECTOR = "app.kubernetes.io/name=web-api,app.kubernetes.io/instance=er-platform,er.dupezero.com/color={colour}"
SECRET_NAME = "er/prod/app/erserver"


class Runner:
    def __call__(self, args, allow_failure=False, redact=()):
        result = subprocess.run(args, text=True, capture_output=True, check=False)
        if result.returncode == 0:
            return result
        if allow_failure:
            return result
        message = result.stderr.strip() or f"exit {result.returncode}"
        for value in redact:
            message = message.replace(value, "[redacted]")
        raise RuntimeError(f"{args[0]} {args[1]} failed: {message}")


def timeout_seconds():
    return int(os.environ.get("DISRUPTION_TIMEOUT_SECONDS", "1200"))


def poll_seconds():
    return int(os.environ.get("DISRUPTION_POLL_SECONDS", "5"))


def evidence_path():
    return Path(os.environ.get("DISRUPTION_EVIDENCE", "/tmp/deploy-disruption-evidence.json"))


def load_evidence():
    path = evidence_path()
    if path.exists():
        return json.loads(path.read_text())
    return {"schemaVersion": 1}


def save_evidence(evidence):
    path = evidence_path()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(evidence, indent=2, sort_keys=True) + "\n")


def kubectl_json(runner, namespace, args):
    result = runner(["kubectl", "-n", namespace, *args])
    return json.loads(result.stdout)


def active_colour(runner, namespace):
    colour = runner([
        "kubectl", "-n", namespace, "get", "svc", "er-web",
        "-o", "jsonpath={.spec.selector.er\\.dupezero\\.com/color}",
    ]).stdout.strip()
    if colour not in ("blue", "green"):
        raise RuntimeError(f"live er-web Service has invalid colour {colour!r}")
    return colour


def all_pods(runner, namespace, colour):
    return kubectl_json(runner, namespace, ["get", "pods", "-l", SELECTOR.format(colour=colour), "-o", "json"])["items"]


def is_ready(pod):
    statuses = pod.get("status", {}).get("containerStatuses", [])
    ready_names = {status["name"] for status in statuses if status.get("ready")}
    return (
        not pod.get("metadata", {}).get("deletionTimestamp")
        and pod.get("status", {}).get("phase") == "Running"
        and {"er-server", "er-web"}.issubset(ready_names)
    )


def ready_pods(runner, namespace, colour):
    return sorted((pod for pod in all_pods(runner, namespace, colour) if is_ready(pod)), key=lambda pod: pod["metadata"]["name"])


def pod_summary(pods):
    return [
        {
            "name": pod["metadata"]["name"],
            "uid": pod["metadata"]["uid"],
            "node": pod.get("spec", {}).get("nodeName", ""),
            "serviceAccount": pod.get("spec", {}).get("serviceAccountName", ""),
        }
        for pod in pods
    ]


def require_pair(pods):
    if len(pods) != 2:
        raise RuntimeError(f"active colour must have two ready replicas, found {len(pods)}")
    for pod in pods:
        if pod.get("spec", {}).get("serviceAccountName") != "er-api":
            raise RuntimeError(f"{pod['metadata']['name']} is not using the er-api ServiceAccount")
    return pod_summary(pods)


def pdb(runner, namespace, colour):
    document = kubectl_json(runner, namespace, ["get", "pdb", f"web-api-{colour}", "-o", "json"])
    status = document.get("status", {})
    summary = {
        "minAvailable": document.get("spec", {}).get("minAvailable"),
        "currentHealthy": status.get("currentHealthy", 0),
        "desiredHealthy": status.get("desiredHealthy", 0),
        "disruptionsAllowed": status.get("disruptionsAllowed", 0),
        "expectedPods": status.get("expectedPods", 0),
    }
    if summary["minAvailable"] != 1 or summary["currentHealthy"] < 1:
        raise RuntimeError(f"PDB lost its availability contract: {summary}")
    return summary


def pod_identity(runner, cluster, namespace):
    document = json.loads(runner([
        "aws", "eks", "list-pod-identity-associations", "--cluster-name", cluster,
        "--namespace", namespace, "--service-account", "er-api",
        "--region", os.environ.get("AWS_REGION", "us-east-2"),
    ]).stdout)
    associations = document.get("associations", [])
    if len(associations) != 1:
        raise RuntimeError(f"expected one er-api pod-identity association, found {len(associations)}")
    association = associations[0]
    return {
        "associationArn": association.get("associationArn", ""),
        "associationId": association.get("associationId", ""),
        "roleArn": association.get("roleArn", ""),
    }


def wait_for(description, predicate, sleeper, diagnostics=None):
    deadline = time.monotonic() + timeout_seconds()
    while True:
        result = predicate()
        if result is not None:
            return result
        if time.monotonic() >= deadline:
            detail = "" if diagnostics is None else f"; {diagnostics()}"
            raise RuntimeError(f"timed out waiting for {description}{detail}")
        sleeper(poll_seconds())


def wait_projected_nonce(runner, namespace, expected, sleeper):
    encoded = None if expected is None else base64.b64encode(expected.encode()).decode()

    def projected():
        secret = kubectl_json(runner, namespace, ["get", "secret", "er-erserver-env", "-o", "json"])
        return secret.get("data", {}) if secret.get("data", {}).get(NONCE_KEY) == encoded else None

    return wait_for(f"ExternalSecret nonce {expected!r}", projected, sleeper)


def force_sync(runner, namespace):
    runner([
        "kubectl", "-n", namespace, "annotate", "externalsecret", "er-erserver",
        f"force-sync={time.time_ns()}", "--overwrite",
    ])


def log_terminating(runner, namespace, pods):
    for pod in pods:
        metadata = pod.get("metadata", {})
        if not metadata.get("deletionTimestamp"):
            continue
        for container in ("er-web", "er-server"):
            result = runner([
                "kubectl", "-n", namespace, "exec", metadata["name"], "-c", container,
                "--", "cat", "/dev/termination-log",
            ], allow_failure=True)
            if result.stdout.strip():
                print(f"{metadata['name']}/{container}: {result.stdout.strip()}", flush=True)


def wait_rollout(runner, namespace, colour, previous_uids, sleeper):
    previous = set(previous_uids)

    def rolled():
        pods = all_pods(runner, namespace, colour)
        log_terminating(runner, namespace, pods)
        pdb(runner, namespace, colour)
        current = sorted((pod for pod in pods if is_ready(pod)), key=lambda pod: pod["metadata"]["name"])
        old_remaining = previous & {pod["metadata"]["uid"] for pod in pods}
        if len(current) == 2 and not old_remaining:
            runner([
                "kubectl", "-n", namespace, "rollout", "status", f"deploy/web-api-{colour}",
                f"--timeout={timeout_seconds()}s",
            ])
            return require_pair(current)
        return None

    return wait_for(
        "both web replicas to roll",
        rolled,
        sleeper,
        diagnostics=lambda: {"pods": pod_summary(all_pods(runner, namespace, colour)), "previousUids": sorted(previous)},
    )


def get_secret(runner):
    document = json.loads(runner([
        "aws", "secretsmanager", "get-secret-value", "--secret-id", SECRET_NAME,
        "--region", os.environ.get("AWS_REGION", "us-east-2"),
    ]).stdout)
    payload = document["SecretString"]
    if not isinstance(json.loads(payload), dict):
        raise RuntimeError("erserver secret must be a JSON object")
    return payload


def put_secret(runner, payload):
    runner([
        "aws", "secretsmanager", "put-secret-value", "--secret-id", SECRET_NAME,
        "--secret-string", payload, "--region", os.environ.get("AWS_REGION", "us-east-2"),
    ], redact=(payload,))


def restore_secret(runner, namespace, original):
    put_secret(runner, original)
    force_sync(runner, namespace)


def secret_rotation(runner, sleeper):
    namespace = os.environ.get("CI_NAMESPACE", "app")
    cluster = os.environ.get("CLUSTER", "er-prod")
    runner(["kubectl", "-n", "reloader", "rollout", "status", "deploy/reloader-reloader", "--timeout=120s"])
    colour = active_colour(runner, namespace)
    before = require_pair(ready_pods(runner, namespace, colour))
    before_pdb = pdb(runner, namespace, colour)
    identity = pod_identity(runner, cluster, namespace)
    original = get_secret(runner)
    values = json.loads(original)
    nonce = f"{os.environ.get('GITHUB_RUN_ID', 'manual')}-{time.time_ns()}"
    values[NONCE_KEY] = nonce
    rotated = json.dumps(values, separators=(",", ":"))
    modified = False
    evidence = load_evidence()
    evidence["secretRotation"] = {
        "status": "started",
        "colour": colour,
        "before": {"pods": before, "pdb": before_pdb},
        "podIdentity": identity,
        "reloaderReady": True,
    }
    save_evidence(evidence)
    try:
        put_secret(runner, rotated)
        modified = True
        evidence["secretRotation"]["sourceVersionChanged"] = True
        save_evidence(evidence)
        print("secret rotation: source version changed; forcing ExternalSecret synchronization", flush=True)
        force_sync(runner, namespace)
        wait_projected_nonce(runner, namespace, nonce, sleeper)
        evidence["secretRotation"]["projectedNonceObserved"] = True
        save_evidence(evidence)
        print("secret rotation: projected nonce observed; waiting for both replicas", flush=True)
        after_nonce = wait_rollout(runner, namespace, colour, [pod["uid"] for pod in before], sleeper)
        evidence["secretRotation"]["afterNonce"] = {"pods": after_nonce, "pdb": pdb(runner, namespace, colour)}
        save_evidence(evidence)
        print("secret rotation: both replicas rolled; restoring the original secret", flush=True)
        if pod_identity(runner, cluster, namespace) != identity:
            raise RuntimeError("pod-identity association changed during secret rotation")
        put_secret(runner, original)
        modified = False
        evidence["secretRotation"]["sourceRestored"] = True
        save_evidence(evidence)
        force_sync(runner, namespace)
        wait_projected_nonce(runner, namespace, None, sleeper)
        after_restore = wait_rollout(runner, namespace, colour, [pod["uid"] for pod in after_nonce], sleeper)
        if pod_identity(runner, cluster, namespace) != identity:
            raise RuntimeError("pod-identity association changed during secret restoration")
    except Exception as error:
        evidence["secretRotation"]["status"] = "failed"
        evidence["secretRotation"]["error"] = str(error)
        evidence["secretRotation"]["currentPods"] = pod_summary(all_pods(runner, namespace, colour))
        save_evidence(evidence)
        raise
    finally:
        if modified:
            restore_secret(runner, namespace, original)
            evidence["secretRotation"]["sourceRestoredOnCleanup"] = True
            save_evidence(evidence)
    evidence["secretRotation"].update({
        "status": "passed",
        "afterRestore": {"pods": after_restore, "pdb": pdb(runner, namespace, colour)},
        "projectedNonceRemoved": True,
    })
    save_evidence(evidence)
    print(f"secret rotation: both replicas rolled twice; original secret restored; pod identity {identity['associationId']} unchanged")
    return evidence


def uncordon(runner, namespace, node):
    result = runner(["kubectl", "-n", namespace, "uncordon", node], allow_failure=True)
    if getattr(result, "returncode", 0) != 0:
        existing = runner(["kubectl", "-n", namespace, "get", "node", node], allow_failure=True)
        if getattr(existing, "returncode", 0) == 0:
            raise RuntimeError(f"node {node} still exists but could not be uncordoned")


def node_drain(runner, sleeper):
    namespace = os.environ.get("CI_NAMESPACE", "app")
    cluster = os.environ.get("CLUSTER", "er-prod")
    colour = active_colour(runner, namespace)
    before = require_pair(ready_pods(runner, namespace, colour))
    before_pdb = pdb(runner, namespace, colour)
    if before_pdb["disruptionsAllowed"] < 1:
        raise RuntimeError(f"PDB does not allow one voluntary disruption: {before_pdb}")
    identity = pod_identity(runner, cluster, namespace)
    victim = before[0]
    survivor = before[1]
    node = victim["node"]
    if not node:
        raise RuntimeError(f"{victim['name']} has no assigned node")
    selector = SELECTOR.format(colour=colour)
    evidence = load_evidence()
    evidence["nodeDrain"] = {
        "status": "started",
        "colour": colour,
        "node": node,
        "evictedUid": victim["uid"],
        "survivingUid": survivor["uid"],
        "before": before,
        "pdb": before_pdb,
        "podIdentity": identity,
    }
    save_evidence(evidence)
    cordoned = False
    try:
        runner(["kubectl", "-n", namespace, "cordon", node])
        cordoned = True
        runner([
            "kubectl", "-n", namespace, "drain", node,
            "--ignore-daemonsets", "--delete-emptydir-data", "--grace-period=-1", "--timeout=65m",
            "--pod-selector", selector,
        ])
        uncordon(runner, namespace, node)
        cordoned = False

        def drained():
            pods = all_pods(runner, namespace, colour)
            log_terminating(runner, namespace, pods)
            pdb(runner, namespace, colour)
            current = sorted((pod for pod in pods if is_ready(pod)), key=lambda pod: pod["metadata"]["name"])
            summaries = pod_summary(current)
            uids = {pod["uid"] for pod in summaries}
            if victim["uid"] in {pod["metadata"]["uid"] for pod in pods} or survivor["uid"] not in uids or len(current) != 2:
                return None
            replacements = [pod for pod in summaries if pod["uid"] not in {victim["uid"], survivor["uid"]}]
            return summaries if len(replacements) == 1 else None

        after = wait_for(
            "the evicted replica to be replaced",
            drained,
            sleeper,
            diagnostics=lambda: {"pods": pod_summary(all_pods(runner, namespace, colour))},
        )
        if pod_identity(runner, cluster, namespace) != identity:
            raise RuntimeError("pod-identity association changed during node drain")
    except Exception as error:
        evidence["nodeDrain"]["status"] = "failed"
        evidence["nodeDrain"]["error"] = str(error)
        evidence["nodeDrain"]["currentPods"] = pod_summary(all_pods(runner, namespace, colour))
        save_evidence(evidence)
        raise
    finally:
        if cordoned:
            uncordon(runner, namespace, node)
    replacement = next(pod for pod in after if pod["uid"] not in {victim["uid"], survivor["uid"]})
    evidence["nodeDrain"].update({
        "status": "passed",
        "replacement": replacement,
        "after": after,
        "afterPdb": pdb(runner, namespace, colour),
    })
    save_evidence(evidence)
    print(f"node drain: {victim['uid']} evicted from {node}; {survivor['uid']} survived; replacement {replacement['uid']} on {replacement['node']}")
    return evidence


def main(argv=None, runner=None, sleeper=time.sleep):
    args = sys.argv[1:] if argv is None else argv
    if len(args) != 1 or args[0] not in ("secret", "drain"):
        raise SystemExit("usage: deploy-disruption.py secret|drain")
    runner = runner or Runner()
    if args[0] == "secret":
        return secret_rotation(runner, sleeper)
    return node_drain(runner, sleeper)


if __name__ == "__main__":
    main()
