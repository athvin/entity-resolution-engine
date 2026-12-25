#!/usr/bin/env python3
"""Cross-chart selector gate for the two Helm charts.

`helm lint`, `helm template` and `kubeconform` all answer "is each document
well-formed". None of them answers the question that actually broke:

> does this selector match any pod that exists?

`allow-alb-to-web`'s `podSelector` said `app.kubernetes.io/name: er-web`, from
when the BFF was its own Deployment. After the pods were merged the only pod
carries `name: web-api`, so the policy matched NOTHING — and the namespace's
`default-deny-ingress` would have blackholed the ALB the first time
`ingress.enabled` was flipped on. Every document was valid YAML, valid against
the Kubernetes schema, and lint-clean. It had been wrong for weeks.

The two charts are why no single-chart check could see it: the policy is in
`er-dev-namespace` and the pod it selects is in `er-platform`. This renders both
and intersects them.

Generalised to the bug CLASS rather than the one instance, because the colour
dimension is about to add selectors that are supposed to resolve to different
pods and the same mistake would be invisible again:

  1. every Service selector matches at least one rendered pod
  2. every NetworkPolicy podSelector matches at least one rendered pod
  3. the ALB ingress hole does NOT open the control plane's port

(3) is the one that is a security property rather than a correctness one. §4.1
says "er-api is on no load balancer in any environment"; after the pod merge
that holds only because the hole is PORT-scoped, since the selector necessarily
matches a pod that also serves er-api on 8000. A reviewer widening the port list
would quietly publish the control plane, and nothing else in the tree would
notice.

Rename detection, the property every gate in this repo needs: if the render
produced no pods, no Services or no NetworkPolicies, this exits 2 rather than
reporting success. A gate that passes having examined nothing is worse than no
gate.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
from pathlib import Path

from deploy_freeze import extract_deployments

try:
    import yaml
except ModuleNotFoundError:  # pragma: no cover - the workflow installs it
    print(
        "charts-check: PyYAML is required and was not importable.\n"
        "The workflow installs it explicitly rather than relying on the runner "
        "image, so this failing means that step is gone — fix it there. Do not "
        "let this pass as green.",
        file=sys.stderr,
    )
    raise SystemExit(2) from None

REPO_CHART = "infra/k8s/charts/er-platform"
NS_CHART = "infra/k8s/charts/er-dev-namespace"

# The namespace both renders agree on: er-dev-namespace CREATES it (installed
# into `default`), er-platform is installed INTO it.
NAMESPACE = "ci"


def render_manifest(args: list[str]) -> str:
    done = subprocess.run(
        ["helm", "template", *args], capture_output=True, text=True, check=False
    )
    if done.returncode != 0:
        print(f"charts-check: helm template failed\n{done.stderr}", file=sys.stderr)
        raise SystemExit(1)
    return done.stdout


def render(args: list[str]) -> list[dict]:
    """`helm template` one chart into a list of manifests."""
    return [doc for doc in yaml.safe_load_all(render_manifest(args)) if doc]


def check_frozen_deployments(problems: list[str]) -> None:
    base = [
        "er-platform", REPO_CHART, "--namespace", NAMESPACE,
        "--set", f"developer={NAMESPACE}", "--set", "efs.fileSystemId=fs-0",
        "--set", "efs.accessPointId=fsap-0", "--set", "color.green.replicas=1",
    ]
    colors = ("blue", "green")
    installed = extract_deployments(render_manifest(base), NAMESPACE, colors)
    changed = [*base, "--set", "api.resources.requests.memory=600Mi",
               "--set", "color.green.browserApp=true"]
    with tempfile.TemporaryDirectory() as directory:
        blue = Path(directory) / "blue.yaml"
        blue.write_text(installed["blue"], encoding="utf-8")
        staging = [*changed, "--set-file", f"color.blue.frozenManifest={blue}"]
        staged = extract_deployments(render_manifest(staging), NAMESPACE, colors)
        if staged["blue"] != installed["blue"]:
            problems.append("staging a candidate with new resources changed the live Deployment")
        if staged["green"] == installed["green"]:
            problems.append("staging did not render the candidate's new settings")

        green = Path(directory) / "green.yaml"
        green.write_text(staged["green"], encoding="utf-8")
        for active in colors:
            selected = extract_deployments(render_manifest([
                *staging, "--set-file", f"color.green.frozenManifest={green}",
                "--set", f"color.active={active}",
            ]), NAMESPACE, colors)
            if selected != staged:
                problems.append(f"selecting {active} changed a Deployment from staging")

        wrong_color = subprocess.run(
            ["helm", "template", *base, "--set-file", f"color.green.frozenManifest={blue}"],
            capture_output=True, text=True, check=False,
        )
        if wrong_color.returncode == 0 or "must be Deployment" not in wrong_color.stderr:
            problems.append("a frozen Deployment was accepted for the wrong colour")


def check_pipeline_images(platform: list[dict], deploy: dict, problems: list[str]) -> None:
    jobs = {
        doc["metadata"]["name"]: doc
        for doc in platform
        if doc.get("kind") == "Job"
    }
    plan = jobs.get("er-tenant-migrate-plan")
    if plan is None:
        problems.append("the pre-upgrade tenant lake plan is missing")
    else:
        annotations = plan["metadata"].get("annotations", {})
        if annotations.get("helm.sh/hook") != "pre-upgrade":
            problems.append("the tenant lake plan must be a pre-upgrade-only hook")
        command = plan["spec"]["template"]["spec"]["containers"][0].get("command")
        if command != ["er-server", "migrate-tenants", "--plan"]:
            problems.append(f"the tenant lake plan has the wrong command: {command}")
    if "er-tenant-migrate" in jobs:
        problems.append("the tenant apply must run after cutover, not as a Helm hook")

    for name in ("er-schema-migrate", "er-web-db-migrate", "er-tenant-migrate-plan"):
        image = jobs[name]["spec"]["template"]["spec"]["containers"][0]["image"]
        if not image.endswith("@sha256:candidate"):
            problems.append(f"{name} must use the migrator image, got {image}")

    for doc in platform:
        kind = doc.get("kind")
        name = doc["metadata"]["name"]
        if kind == "Deployment" and name == "er-dispatcher":
            image = doc["spec"]["template"]["spec"]["containers"][0]["image"]
            if not image.endswith("@sha256:active"):
                problems.append(f"the dispatcher must use the active image, got {image}")
        if kind == "CronJob" and name in ("er-tenant-drift", "er-cost-roll"):
            image = doc["spec"]["jobTemplate"]["spec"]["template"]["spec"]["containers"][0]["image"]
            if not image.endswith("@sha256:active"):
                problems.append(f"{name} must use the active image, got {image}")
        if kind == "ConfigMap" and name == "er-task-template":
            for template in doc["data"].values():
                if "er-api@sha256:active" not in template:
                    problems.append("the task template must use the active image")
                    break

    for name in ("deploy-dev", "deploy-prod"):
        steps = deploy["jobs"][name]["steps"]
        sweep = next((i for i, step in enumerate(steps) if step.get("name") == "Run tenant migrations with the active dispatcher"), None)
        cutover = next(i for i, step in enumerate(steps) if step.get("name") == "Cut over")
        retire = next(i for i, step in enumerate(steps) if step.get("name") == "Retire the old colour")
        if sweep is None or not cutover < sweep < retire:
            problems.append(f"{name} must run the tenant sweep after cutover and before retirement")
        for step_name in ("Deploy the inactive colour", "Cut over"):
            step = next(step for step in steps if step.get("name") == step_name)
            if step.get("env", {}).get("LIVE_API") != "${{ steps.colour.outputs.live_api }}":
                problems.append(f"{name}/{step_name} must receive the live API digest")


def pod_templates(docs: list[dict]) -> list[tuple[str, dict]]:
    """(name, labels) for every pod template in the render.

    Deployments and StatefulSets only: a Job's pod is not a Service backend, and
    a CronJob's is not either. Including them would let a selector "match" a pod
    that exists for ninety seconds a day.
    """
    out = []
    for doc in docs:
        if doc.get("kind") not in ("Deployment", "StatefulSet"):
            continue
        labels = doc["spec"]["template"]["metadata"].get("labels", {})
        out.append((doc["metadata"]["name"], labels))
    return out


def matches(selector: dict, labels: dict) -> bool:
    return all(labels.get(key) == value for key, value in selector.items())


def main() -> int:
    platform = render(
        [
            "er-platform",
            REPO_CHART,
            "--namespace",
            NAMESPACE,
            "--set",
            f"developer={NAMESPACE}",
            # Required to install; any syntactically valid value renders.
            "--set",
            "efs.fileSystemId=fs-0",
            "--set",
            "efs.accessPointId=fsap-0",
            # The edge is off by default. Render it ON: the whole point is to
            # check the objects that only exist once someone enables it, which
            # is exactly when nobody is looking at this file.
            "--set",
            "ingress.enabled=true",
            "--set",
            "ingress.certificateArn=arn:aws:acm:us-east-2:0:certificate/0",
            # The TargetGroupBinding only renders once an ARN is set (prod's
            # edge), so render it ON here — the same reason ingress is on
            # above: the check exists for the objects nobody sees until the
            # environment that needs them is live.
            "--set",
            "edge.targetGroupArn=arn:aws:elasticloadbalancing:us-east-2:0:targetgroup/t/0",
            "--set", "edge.customerTargetGroupArn=arn:customer",
            "--set", "edge.browserTargetGroupArn=arn:browser",
            "--set", "color.blue.customerApi=true",
            "--set", "color.blue.browserApp=true",
            "--set", "efs.browserAssetsAccessPointId=fsap-browser",
            "--set", "images.api.digest=sha256:active",
            "--set", "images.migrator.digest=sha256:candidate",
            "--set", "costRoll.enabled=true",
        ]
    )
    namespace_chart = render(
        [
            NAMESPACE,
            NS_CHART,
            "--namespace",
            "default",
            "--set",
            f"developer={NAMESPACE}",
            # Same reasoning: the hole only renders when the edge is enabled,
            # and the two flags are meant to be flipped together.
            "--set",
            "webIngressFromVpc.enabled=true",
            "--set", "webIngressFromVpc.customerApi=true",
            "--set", "webIngressFromVpc.browserApp=true",
        ]
    )

    # A healthy migration took 13 minutes on er-dev. If Helm or Actions
    # expires first, it rolls back before observing the Job's real result.
    deploy = yaml.safe_load(Path(".github/workflows/deploy.yml").read_text())
    helm_minutes = int(deploy["env"]["MIGRATION_HELM_TIMEOUT_MINUTES"])
    for job in platform:
        if job["kind"] == "Job" and "helm.sh/hook" in job["metadata"].get("annotations", {}):
            deadline = job["spec"].get("activeDeadlineSeconds")
            if deadline is not None and deadline >= helm_minutes * 60:
                raise ValueError(f"{job['metadata']['name']} can outlive the {helm_minutes}m Helm wait")
    for name in ("deploy-dev", "deploy-prod"):
        if deploy["jobs"][name]["timeout-minutes"] <= 2 * helm_minutes:
            raise ValueError(f"{name} needs time for the Helm wait and atomic rollback")

    pods = pod_templates(platform)
    services = [d for d in platform if d.get("kind") == "Service"]
    policies = [d for d in namespace_chart if d.get("kind") == "NetworkPolicy"]

    print(f"charts-check: {len(pods)} pod template(s): {[n for n, _ in pods]}")
    print(f"charts-check: {len(services)} Service(s), {len(policies)} NetworkPolicy(s)")

    if not pods or not services or not policies:
        print(
            "charts-check: the render produced no pods, no Services or no "
            "NetworkPolicies — a chart or a template must have moved. Fix the "
            "render arguments in scripts/ci/charts-check.py; do not let this "
            "pass as green.",
            file=sys.stderr,
        )
        return 2

    problems: list[str] = []

    check_pipeline_images(platform, deploy, problems)

    # (1) every Service selector resolves to a pod
    for svc in services:
        selector = svc["spec"].get("selector")
        name = svc["metadata"]["name"]
        if not selector:
            problems.append(f"Service/{name} has no selector")
            continue
        hit = [pod for pod, labels in pods if matches(selector, labels)]
        if not hit:
            problems.append(
                f"Service/{name} selector {selector} matches NO pod — it would "
                f"have no endpoints and answer connection-refused"
            )
        else:
            print(f"  Service/{name} -> {hit}")

    # (2) every NetworkPolicy podSelector resolves to a pod. An EMPTY selector
    # ({}) is the documented all-pods-in-this-namespace form that
    # `default-deny-ingress` uses deliberately, so it is not a finding.
    for pol in policies:
        name = pol["metadata"]["name"]
        selector = pol["spec"].get("podSelector", {})
        if not selector or not selector.get("matchLabels"):
            print(f"  NetworkPolicy/{name} -> all pods (empty selector, by design)")
            continue
        labels = selector["matchLabels"]
        hit = [pod for pod, pod_labels in pods if matches(labels, pod_labels)]
        if not hit:
            problems.append(
                f"NetworkPolicy/{name} podSelector {labels} matches NO pod — the "
                f"rule is inert, and with default-deny-ingress in the same "
                f"namespace whatever it was meant to admit is blackholed"
            )
        else:
            print(f"  NetworkPolicy/{name} -> {hit}")

    # (3) the ALB hole must not reach the control plane
    alb = next((p for p in policies if p["metadata"]["name"] == "allow-alb-to-web"), None)
    api = next((s for s in services if s["metadata"]["name"] == "er-api"), None)
    if alb is None or api is None:
        problems.append(
            "expected a NetworkPolicy/allow-alb-to-web and a Service/er-api to "
            "check the §4.1 boundary against; one is missing, so this check "
            "examined nothing"
        )
    else:
        open_ports = {
            port["port"]
            for rule in alb["spec"].get("ingress", [])
            for port in rule.get("ports", [])
        }
        api_ports = {port["port"] for port in api["spec"]["ports"]}
        print(f"  allow-alb-to-web opens {sorted(open_ports)}; er-api is on {sorted(api_ports)}")
        if open_ports != {3000, 8001, 8002}:
            problems.append(f"expected web, customer and browser ports, got {open_ports}")
        exposed = open_ports & api_ports
        if exposed:
            problems.append(
                f"the ALB ingress hole opens {sorted(exposed)}, which is er-api's "
                f"port: §4.1 says er-api is on no load balancer in ANY "
                f"environment, and after the pod merge only the PORT list keeps "
                f"that true"
            )

    # Each target group must bind the Service that stages ALB registration.
    bindings = {d["metadata"]["name"]: d["spec"] for d in platform if d["kind"] == "TargetGroupBinding"}
    by_name = {s["metadata"]["name"]: s["spec"] for s in services}
    for name, port, target in (("er-web", 3000, "http"), ("er-customer-api", 8001, "customer-api"),
                               ("er-browser", 8002, "browser-app")):
        edge_name = name + "-edge"
        ref = bindings.get(name, {}).get("serviceRef")
        ports = {(p["port"], p["targetPort"]) for p in by_name.get(edge_name, {}).get("ports", [])}
        if ref != {"name": edge_name, "port": port} or ports != {(port, target)}:
            problems.append(f"TargetGroupBinding/{name} must bind Service/{edge_name}:{port}")
        else:
            print(f"  TargetGroupBinding/{name} -> Service/{edge_name}:{port}")

    # (4) the live pair and the preview pair must select DIFFERENT colours
    #
    # The one failure that would make the whole cutover decorative without
    # looking broken: a preview Service pointing at the colour already serving.
    # The deploy's smoke test runs against the previews, so if they aim at the
    # live pod it passes by testing production, every time, and the new colour
    # is promoted having been checked by nothing.
    #
    # The chart makes it unrepresentable today — `er-platform.inactiveColor` is
    # DERIVED from `color.active` rather than configured, and an invalid colour
    # is a `fail` at render. This is the belt: a hand-edit of services.yaml that
    # pasted the wrong helper call would restore the hazard, and nothing else
    # would notice.
    COLOR = "er.dupezero.com/color"
    live_pair = {"er-api", "er-web"}
    preview_pair = {"er-api-preview", "er-web-preview"}
    colour_of = {
        svc["metadata"]["name"]: (svc["spec"].get("selector") or {}).get(COLOR)
        for svc in services
    }
    present_live = live_pair & colour_of.keys()
    present_preview = preview_pair & colour_of.keys()

    if not present_live or not present_preview:
        problems.append(
            f"expected the live pair {sorted(live_pair)} and the preview pair "
            f"{sorted(preview_pair)} to render, got {sorted(colour_of)} — the "
            f"colour check examined nothing"
        )
    else:
        live_colours = {colour_of[n] for n in present_live}
        preview_colours = {colour_of[n] for n in present_preview}
        print(f"  live {sorted(present_live)} -> {sorted(live_colours)}; "
              f"preview {sorted(present_preview)} -> {sorted(preview_colours)}")
        if None in live_colours | preview_colours:
            problems.append(
                f"a Service selector carries no {COLOR}: live={sorted(live_colours)} "
                f"preview={sorted(preview_colours)}. Without it the Service selects "
                f"BOTH colours at once, so a cutover would never move traffic"
            )
        elif len(live_colours) != 1 or len(preview_colours) != 1:
            problems.append(
                f"the pairs disagree internally: live={sorted(live_colours)} "
                f"preview={sorted(preview_colours)}. er-api and er-web are the same "
                f"pod, so they must always select the same colour"
            )
        elif live_colours == preview_colours:
            problems.append(
                f"the preview Services select {sorted(preview_colours)}, which is the "
                f"LIVE colour: the deploy's smoke test would pass by testing what is "
                f"already in production, and promote the new colour having checked "
                f"nothing"
            )

    # ---- 5. a pre-install hook may not need a release-managed ServiceAccount
    #
    # Helm applies NO release resource until every pre-install hook has
    # completed, so a hook pod naming a ServiceAccount that the chart declares
    # without a hook annotation can never be admitted:
    #
    #   pods "er-schema-migrate-" is forbidden: error looking up service
    #   account ci/er-api: serviceaccount not found
    #
    # The Job then creates no pod, Helm's hook wait times out, and `--atomic`
    # uninstalls the release. This is invisible on an upgrade — a previous
    # release has already created the ServiceAccount, so only a FIRST install
    # breaks: a new developer namespace, a fresh kind cluster, or a re-install
    # after a rollback uninstalled things. It cost the 2026-11-05 nightly kind
    # run, and no gate would have caught it.
    hook_sas: dict[str, int] = {}
    plain_sas: set[str] = set()
    for doc in platform:
        if doc.get("kind") != "ServiceAccount":
            continue
        ann = (doc["metadata"].get("annotations") or {})
        name = doc["metadata"]["name"]
        if "helm.sh/hook" in ann:
            hook_sas[name] = int(ann.get("helm.sh/hook-weight", 0))
        else:
            plain_sas.add(name)

    pre_hook_pods = 0
    for doc in platform:
        ann = (doc.get("metadata", {}).get("annotations") or {})
        hooks = ann.get("helm.sh/hook", "")
        if not any(h in hooks for h in ("pre-install", "pre-upgrade")):
            continue
        try:
            spec = doc["spec"]["template"]["spec"]
        except (KeyError, TypeError):
            continue  # not a pod-bearing hook (a Secret, a ConfigMap)
        pre_hook_pods += 1
        sa = spec.get("serviceAccountName")
        if sa is None:
            continue
        name = doc["metadata"]["name"]
        weight = int(ann.get("helm.sh/hook-weight", 0))
        if sa in plain_sas:
            problems.append(
                f"the pre-install hook {name!r} names serviceAccountName {sa!r}, "
                f"which this chart declares WITHOUT a helm.sh/hook annotation — so "
                f"it does not exist when the hook runs and the pod is refused. The "
                f"release then fails its first install in any fresh namespace. Either "
                f"drop serviceAccountName (the default SA is right for a hook that "
                f"only reaches Postgres) or give {sa!r} its own hook at a lower weight"
            )
        elif sa in hook_sas and hook_sas[sa] >= weight:
            problems.append(
                f"the pre-install hook {name!r} (weight {weight}) names hook "
                f"ServiceAccount {sa!r} at weight {hook_sas[sa]}. The account must "
                f"sort STRICTLY EARLIER or it may not exist yet"
            )
    if pre_hook_pods == 0:
        problems.append(
            "no pre-install/pre-upgrade hook pod was found in the er-platform "
            "render — the schema and drizzle migrate hooks should both be here, so "
            "this check examined nothing"
        )
    else:
        print(f"  {pre_hook_pods} pre-install hook pod(s); "
              f"hook SAs {sorted(hook_sas)}, release SAs {sorted(plain_sas)}")

    # A developer database must not overwrite the shared queue series. Check
    # both canonical deployments, developer namespaces and crossed env/name pairs.
    for environment, ns, enabled in [
        ("dev", "ci", "true"), ("prod", "app", "true"),
        ("dev", "alice", "false"), ("prod", "alice", "false"),
        ("dev", "app", "false"), ("prod", "ci", "false"),
    ]:
        docs = render([
            "er-platform", REPO_CHART, "--namespace", ns,
            "--set", f"environment={environment}", "--set", f"developer={ns}",
            "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0",
        ])
        publishers = 0
        for doc in docs:
            if doc.get("kind") != "Deployment":
                continue
            for container in doc["spec"]["template"]["spec"]["containers"]:
                settings = {e["name"]: e.get("value") for e in container.get("env", [])}
                if "ER_PG_DSN" not in settings:
                    continue
                publishers += 1
                if settings.get("ER_OPERATIONAL_METRICS") != enabled:
                    problems.append(f"{environment}/{ns}/{container['name']}: operational metric scope must be {enabled}")
        if publishers < 2:
            problems.append(f"{environment}/{ns}: metric scope check missed API or dispatcher")

    # Registration overlap must affect only the edge Service, never recreate
    # a serving pod or erase the canonical live/preview colour selectors.
    for active in ("blue", "green"):
        args = ["er-platform", REPO_CHART, "--namespace", NAMESPACE,
                "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0",
                "--set", "edge.targetGroupArn=arn:test", "--set", "edge.customerTargetGroupArn=arn:customer",
                "--set", "edge.browserTargetGroupArn=arn:browser",
                "--set", f"color.active={active}"]
        normal = render(args)
        overlap = render([*args, "--set", "edge.overlap=true"])
        normal_deploys = {d["metadata"]["name"]: d["spec"] for d in normal if d["kind"] == "Deployment"}
        overlap_deploys = {d["metadata"]["name"]: d["spec"] for d in overlap if d["kind"] == "Deployment"}
        if normal_deploys != overlap_deploys:
            problems.append("edge overlap must not change any Deployment spec")
        # First rollout of the Rust customer listener: only the inactive
        # pod may change. Both Services must use that listener's named port.
        inactive = "green" if active == "blue" else "blue"
        staged = render([*args, "--set", f"color.{inactive}.customerApi=true"])
        deployments = {d["metadata"]["name"]: d["spec"] for d in staged if d["kind"] == "Deployment"}
        if deployments[f"web-api-{active}"] != normal_deploys[f"web-api-{active}"]:
            problems.append("enabling the preview customer API would restart the live colour")
        containers = deployments[f"web-api-{inactive}"]["template"]["spec"]["containers"]
        server = next(c for c in containers if c["name"] == "er-server")
        ports = {p["name"]: p["containerPort"] for p in server["ports"]}
        env = {e["name"]: e for e in server["env"]}
        if ports.get("customer-api") != 8001 or env.get("ER_CUSTOMER_API_ADDR", {}).get("value") != "0.0.0.0:8001":
            problems.append("the customer Service needs the public Rust listener on port 8001")
        services = {d["metadata"]["name"]: d["spec"] for d in staged if d["kind"] == "Service"}
        for name, colour in (("er-customer-api", active), ("er-customer-api-preview", inactive)):
            spec = services.get(name, {})
            if (spec.get("type") != "ClusterIP" or spec.get("selector", {}).get(COLOR) != colour or
                    spec.get("ports") != [{"name": "customer-api", "port": 8001, "targetPort": "customer-api"}]):
                problems.append(f"{name} must select the customer port on {colour}")
        workspace = render([*args, "--set", f"color.{inactive}.browserApp=true",
                            "--set", "efs.browserAssetsAccessPointId=fsap-browser-test"])
        workspace_deploys = {d["metadata"]["name"]: d["spec"] for d in workspace if d["kind"] == "Deployment"}
        if workspace_deploys[f"web-api-{active}"] != normal_deploys[f"web-api-{active}"]:
            problems.append("staging the workspace listener must preserve the live Deployment")
        pod = workspace_deploys[f"web-api-{inactive}"]["template"]["spec"]
        api = next(c for c in pod["containers"] if c["name"] == "er-server")
        web = next(c for c in pod["containers"] if c["name"] == "er-web")
        stager = next((c for c in pod.get("initContainers", []) if c["name"] == "workspace-assets"), {})
        if stager.get("image") != web["image"] or stager.get("command", [])[:1] != ["/bin/cp"]:
            problems.append("workspace assets must come from the target colour's compiled web build")
        digest = "sha256:" + "a" * 64
        independently_packaged = render([
            *args, "--set", f"color.{inactive}.browserApp=true",
            "--set", "efs.browserAssetsAccessPointId=fsap-browser-test",
            "--set", f"color.{inactive}.workspaceAssets.digest={digest}",
        ])
        with_assets = {d["metadata"]["name"]: d["spec"] for d in independently_packaged
                       if d["kind"] == "Deployment"}
        if with_assets[f"web-api-{active}"] != normal_deploys[f"web-api-{active}"]:
            problems.append("staging an asset-only image must preserve the live Deployment")
        asset_pod = with_assets[f"web-api-{inactive}"]["template"]["spec"]
        asset_init = next(c for c in asset_pod["initContainers"] if c["name"] == "workspace-assets")
        if not asset_init.get("image", "").endswith(f"/er-workspace-assets@{digest}"):
            problems.append("an asset-only image must use the inactive colour's exact digest")
        if asset_pod["containers"] != pod["containers"]:
            problems.append("the workspace asset digest must leave runtime containers untouched")
        if not any(m.get("name") == "workspace-assets" and m.get("readOnly") for m in api["volumeMounts"]):
            problems.append("the Rust workspace listener must have a read-only asset mount")
        browser_env = [v["name"] for v in api["env"]]
        if len(set(browser_env)) != len(browser_env) or next(
            (v.get("value") for v in api["env"] if v["name"] == "ER_BROWSER_ORIGIN"), None
        ) != "http://er-browser:8002":
            problems.append("a private preview needs its own browser origin and unique environment keys")
        publisher = next((c for c in pod.get("initContainers", []) if c["name"] == "publish-workspace-assets"), {})
        if (publisher.get("image") != api["image"] or
                publisher.get("command") != ["er-server", "publish-workspace-assets", "/workspace/assets", "/archive"]):
            problems.append("the inactive Rust release must publish its assets before serving")
        for container in pod["initContainers"] + pod["containers"]:
            archive = [m for m in container.get("volumeMounts", []) if m["name"] == "browser-archive"]
            if container["name"] in ("publish-workspace-assets", "er-server"):
                if (len(archive) != 1 or archive[0]["mountPath"] != "/archive" or
                        bool(archive[0].get("readOnly")) != (container["name"] == "er-server")):
                    problems.append("only the release publisher may write the browser archive")
            elif archive:
                problems.append(f"{container['name']} unexpectedly mounts the release archive")
        archive_pv = next((d["spec"] for d in workspace if d["kind"] == "PersistentVolume" and
                           d["metadata"]["name"] == f"er-browser-assets-{NAMESPACE}"), {})
        claim = next((d["spec"] for d in workspace if d["kind"] == "PersistentVolumeClaim" and
                      d["metadata"]["name"] == "er-browser-assets"), {})
        if (archive_pv.get("csi", {}).get("volumeHandle") != "fs-0::fsap-browser-test" or
                archive_pv.get("claimRef", {}).get("name") != "er-browser-assets" or
                claim.get("volumeName") != f"er-browser-assets-{NAMESPACE}"):
            problems.append("browser assets must bind to their dedicated EFS access point")
        for name, colour in (("er-browser", active), ("er-browser-preview", inactive)):
            spec = next((d["spec"] for d in workspace if d["kind"] == "Service" and d["metadata"]["name"] == name), {})
            if (spec.get("type") != "ClusterIP" or spec.get("selector", {}).get(COLOR) != colour or
                    spec.get("ports") != [{"name": "browser-app", "port": 8002, "targetPort": "browser-app"}]):
                problems.append(f"{name} must select only the workspace listener on {colour}")
        for docs, expected_edge in ((normal, {active}), (overlap, {"blue", "green"})):
            ss = {d["metadata"]["name"]: d for d in docs if d["kind"] == "Service"}
            for name in ("er-web", "er-api"):
                if ss[name]["spec"]["selector"].get(COLOR) != active:
                    problems.append(f"{name}: overlap erased the canonical active colour")
            for name, port in (("er-web-edge", 3000), ("er-customer-api-edge", 8001), ("er-browser-edge", 8002)):
                edge = ss[name]["spec"]
                hits = {labels[COLOR] for _, labels in pod_templates(docs)
                        if matches(edge["selector"], labels)}
                if hits != expected_edge or [p["port"] for p in edge["ports"]] != [port]:
                    problems.append(f"{name}: expected port {port} on {expected_edge}, got {hits}")

    # ---- 6. the app's public origin, per profile (#1397)
    #
    # ERWEB_PUBLIC_BASE_URL is what the Google sign-in redirect URI is built
    # from, and Google compares that URI to the registered one byte for byte.
    # It used to render only under `ingress.enabled`, which prod never sets
    # (its edge is the TargetGroupBinding), so prod silently had no origin at
    # all. Rendered with the REAL values-prod.yaml rather than a --set, because
    # the file is what the deploy layers in and the thing a refactor would move.
    for label, extra, expected in [
        ("prod (values-prod.yaml)",
         ["--namespace", "app", "--set", "developer=app",
          "-f", f"{REPO_CHART}/values-prod.yaml"],
         "https://dupezero.com"),
        ("dev, Ingress on",
         ["--namespace", NAMESPACE, "--set", f"developer={NAMESPACE}",
          "--set", "ingress.enabled=true",
          "--set", "ingress.certificateArn=arn:aws:acm:us-east-2:0:certificate/0"],
         f"https://{NAMESPACE}.dev.dupezero.com"),
        ("dev, no Ingress",
         ["--namespace", NAMESPACE, "--set", f"developer={NAMESPACE}"],
         None),
    ]:
        docs = render(["er-platform", REPO_CHART, *extra,
                       "--set", "efs.fileSystemId=fs-0", "--set", "efs.accessPointId=fsap-0"])
        seen = [
            {e["name"]: e.get("value") for e in c.get("env", [])}.get("ERWEB_PUBLIC_BASE_URL")
            for d in docs if d.get("kind") == "Deployment"
            for c in d["spec"]["template"]["spec"]["containers"] if c["name"] == "er-web"
        ]
        if not seen:
            problems.append(f"public origin, {label}: no er-web container rendered, so "
                            f"this check examined nothing")
        elif set(seen) != {expected}:
            problems.append(f"public origin, {label}: ERWEB_PUBLIC_BASE_URL rendered "
                            f"{sorted(map(str, set(seen)))}, expected {expected!r}")
        else:
            print(f"  ERWEB_PUBLIC_BASE_URL, {label}: {expected!r} on {len(seen)} er-web container(s)")

    check_frozen_deployments(problems)
    if problems:
        print("\ncharts-check FAILED:\n", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1

    print("\ncharts-check passed: every selector resolves, the private API port stays internal, "
          "pre-install hooks can run, and staging and cutover preserve frozen Deployments.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
