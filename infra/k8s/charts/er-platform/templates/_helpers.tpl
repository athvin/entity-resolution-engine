{{/* The developer name: explicit value, else the release namespace. */}}
{{- define "er-platform.developer" -}}
{{- .Values.developer | default .Release.Namespace -}}
{{- end }}

{{/* §9 Secrets Manager names: er/{env}/{namespace}/{erserver,erweb}. */}}
{{- define "er-platform.secretPath" -}}
er/{{ .Values.environment }}/{{ include "er-platform.developer" . }}
{{- end }}

{{/* Common labels (added to everything). Deliberately WITHOUT
     app.kubernetes.io/instance: that key lives in selectorLabels, and the two
     helpers are composed on pod templates — a duplicate key there breaks
     strict decoding. */}}
{{- define "er-platform.labels" -}}
app.kubernetes.io/part-of: er
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ .Chart.Name }}-{{ .Chart.Version }}
{{- end }}

{{/* Selector labels for a component: (dict "root" . "name" "er-api"). */}}
{{- define "er-platform.selectorLabels" -}}
app.kubernetes.io/name: {{ .name }}
app.kubernetes.io/instance: {{ .root.Release.Name }}
{{- with .color }}
er.dupezero.com/color: {{ . }}
{{- end }}
{{- end }}

{{/* The colour the Services currently select. One value, read from one place,
     so the Services and the preview Services cannot disagree about which half
     is live.

     `fail` rather than a lint, because the failure is silent otherwise and the
     chart is the only place that cannot be bypassed: a typo'd
     `--set color.active=gren` renders Services selecting a colour no Deployment
     carries, so they get no endpoints and the namespace serves nothing — while
     `helm upgrade` reports success, because every object applied cleanly. CI
     cannot catch it either; the value arrives on the deploy command line, not
     in the tree. Refusing to render is the only place this is checkable at the
     moment it is wrong. */}}
{{- define "er-platform.activeColor" -}}
{{- $active := .Values.color.active -}}
{{- if not (has $active (list "blue" "green")) -}}
{{- fail (printf "color.active must be \"blue\" or \"green\", got %q — the Services would select a colour no Deployment carries, leaving them with no endpoints while the upgrade reported success" $active) -}}
{{- end -}}
{{- $active -}}
{{- end }}

{{/* The OTHER colour: what a preview Service points at, and what the next
     deploy writes into.

     Derived rather than configured, deliberately. Two independent values would
     let a deploy set `active: blue` and `inactive: blue`, which renders a
     preview Service aimed at the live pod — and then the cutover's smoke test
     passes by testing the thing already in production, which is the one failure
     that would make the whole mechanism decorative without looking broken.
     `scripts/ci/charts-check.py` asserts the result anyway. */}}
{{- define "er-platform.inactiveColor" -}}
{{- if eq .Values.color.active "blue" -}}green{{- else -}}blue{{- end -}}
{{- end }}

{{/* Keep both application containers alive until the external listeners drain.
     The er-web loopback connection to er-server:8000 is deliberately excluded;
     each response on it has a corresponding external listener below. */}}
{{- define "er-platform.connectionDrainPreStop" -}}
exec:
  command:
    - /bin/sh
    - -c
    - |
      connection_count() {
        count=0
        for file in /proc/net/tcp /proc/net/tcp6; do
          [ -r "$file" ] || continue
          while read -r _ local _ state _; do
            [ "$state" = 01 ] || continue
            case "${local##*:}" in
              0BB8|1F41|1F42) count=$((count + 1)) ;;
            esac
          done < "$file"
        done
        printf '%s\n' "$count"
      }
      sleep 45
      remaining=710
      while [ "$remaining" -gt 0 ]; do
        connections="$(connection_count)"
        printf 'preStop drain: %s established external listeners\n' "$connections" | tee -a /dev/termination-log
        if [ "$connections" -eq 0 ]; then
          exit 0
        fi
        remaining=$((remaining - 1))
        sleep 5
      done
      printf 'external listeners still have %s established connections after drain\n' "$connections" >&2
      exit 1
{{- end }}

{{/* Image ref for a component: (dict "root" . "image" .Values.images.api).
     Digest beats tag (§14.2 promote-by-digest); component tag beats the
     shared default. */}}
{{- define "er-platform.image" -}}
{{- $reg := .root.Values.images.registry -}}
{{- if .image.digest -}}
{{ $reg }}/{{ .image.repository }}@{{ .image.digest }}
{{- else -}}
{{ $reg }}/{{ .image.repository }}:{{ .image.tag | default .root.Values.images.tag }}
{{- end -}}
{{- end }}

{{/* The lake prefix: explicit value, else dev/{developer} (§7.3). */}}
{{- define "er-platform.lakePrefix" -}}
{{- .Values.erserver.lake.prefix | default (printf "dev/%s" (include "er-platform.developer" .)) -}}
{{- end }}

{{/* The edge hostname, when one is derivable. */}}
{{- define "er-platform.host" -}}
{{- .Values.ingress.host | default (printf "%s.dev.%s" (include "er-platform.developer" .) .Values.ingress.domain) -}}
{{- end }}

{{/* The app's own absolute origin, ERWEB_PUBLIC_BASE_URL (#1397). An explicit
     `web.publicBaseUrl` wins — prod sets it, because prod has no Ingress and
     its origin is the edge's, not anything derivable here. Otherwise the
     Ingress host when there is one, else EMPTY, and the template renders no
     variable at all: invite links stay relative and Google sign-in stays off,
     because an OIDC redirect URI must match a registered one exactly and must
     never be guessed from a request's Host header. */}}
{{- define "er-platform.publicBaseUrl" -}}
{{- if .Values.web.publicBaseUrl -}}
{{- .Values.web.publicBaseUrl | trimSuffix "/" -}}
{{- else if .Values.ingress.enabled -}}
https://{{ include "er-platform.host" . }}
{{- end -}}
{{- end }}

{{/* Env shared by er-api and er-dispatcher: everything non-secret the two
     erserver processes read (settings.py); secrets arrive via envFrom from
     the ExternalSecret-projected er-erserver-env. */}}
{{- define "er-platform.erserverEnv" -}}
{{/* The per-tenant export readers er-api assumes to stream an S3-backed
     export back (#1240): org -> {role, prefix}, the role named by the recipe Terraform's
     tenant-runner module uses, er-<env>-export-<sha256("<ns>/<org>")[:20]>.
     Derived from the same reviewed registry, so an org without a runner
     identity has no reader either and its S3 export answers 501. */}}
- name: ER_EXPORT_READ_ROLES
  value: {{ include "er-platform.exportReadRoles" . | quote }}
{{/* Who an S3 connection's role must trust (#1662): this environment's roles
     in this account, the pattern er-api serves at GET …/connections/aws-principal.
     Absent, that route answers 503 rather than guessing. */}}
{{- with include "er-platform.connectionPrincipalArnLike" . }}
- name: ER_CONNECTION_PRINCIPAL_ARN_LIKE
  value: {{ . | quote }}
{{- end }}
{{/* Telemetry. RUST_LOG is the §10.4 "log level is environment-configured"
     knob, which no chart has carried until now — an empty value leaves the
     compiled default (er_obs::init::DEFAULT_FILTER), which already pins
     hyper/kube/rustls down so the first deploy with a subscriber installed
     does not bill by the gigabyte.

     OTEL_EXPORTER_OTLP_ENDPOINT is read by er-obs only when set, so shipping
     it now is what makes the exporter a no-deploy change later. */}}
{{- with .Values.otel.logLevel }}
- name: RUST_LOG
  value: {{ . | quote }}
{{- end }}
- name: OTEL_EXPORTER_OTLP_ENDPOINT
  value: {{ .Values.otel.endpoint | quote }}
- name: OTEL_SERVICE_NAMESPACE
  value: "er"
# Only the shared deployment publishes dashboard metrics: developer databases
# otherwise overwrite the same dimensionless queue gauges in ER/Dev.
- name: ER_OPERATIONAL_METRICS
  value: {{ or (and (eq .Values.environment "dev") (eq .Release.Namespace "ci")) (and (eq .Values.environment "prod") (eq .Release.Namespace "app")) | quote }}
- name: ERSERVER_ENV
  value: {{ .Values.environment | quote }}
# The preceding release can already read accepted run configuration pins (#1978).
- name: ER_WRITE_ACCEPTED_CONFIG_PINS
  value: "1"
- name: ERSERVER_CONFIG_ROOT
  value: {{ printf "%s/configs" .Values.efs.mountPath | quote }}
- name: ERSERVER_DROP_ROOT
  value: {{ printf "%s/drop" .Values.efs.mountPath | quote }}
- name: ERSERVER_LAKE_DATA_PATH_TEMPLATE
  value: {{ printf "s3://%s/%s/{ns}/" .Values.erserver.lake.bucket (include "er-platform.lakePrefix" .) | quote }}
{{- with .Values.erserver.tenantDbPrefix }}
- name: ERSERVER_TENANT_DB_PREFIX
  value: {{ . | quote }}
{{- end }}
# The Rust control plane reads its own env names; map the deployed (Python-era)
# secret keys onto them. Per-org lake/config is carried in each org's row
# (POST /v1/orgs with ER_LAKE_* / ER_CONFIG_PATH), not the ERSERVER_* templates.
- name: ER_PG_DSN
  valueFrom:
    secretKeyRef:
      name: er-erserver-env
      key: ERSERVER_DSN
- name: ER_OPERATOR_TOKEN
  valueFrom:
    secretKeyRef:
      name: er-erserver-env
      key: ERSERVER_OPERATOR_TOKEN
{{- with .Values.erserver.salesforceOAuthRedirectUris }}
- name: ER_SF_OAUTH_REDIRECT_URIS
  value: {{ . | quote }}
{{- end }}
{{- end }}

{{/* SES uses the pod identity. The API may select its own backend while the
     dispatcher continues to use the existing backend for run reports. */}}
{{- define "er-platform.mailEnv" -}}
{{- $email := .email -}}
{{- $backend := $email.backend -}}
{{- if .api -}}
{{- $backend = default $backend $email.apiBackend -}}
{{- end -}}
{{- with $backend }}
- name: ER_MAIL_BACKEND
  value: {{ . | quote }}
{{- end }}
{{- with $email.from }}
- name: ER_MAIL_FROM
  value: {{ . | quote }}
{{- end }}
{{- with $email.configurationSet }}
- name: ER_MAIL_CONFIGURATION_SET
  value: {{ . | quote }}
{{- end }}
{{- with $email.accountReplyTo }}
- name: ER_MAIL_ACCOUNT_REPLY_TO
  value: {{ . | quote }}
{{- end }}
{{- end }}

{{/* The pod-level security context all er pods share. The namespace enforces
     PSS baseline (er-dev-namespace); this is most of restricted anyway. */}}
{{- define "er-platform.podSecurityContext" -}}
runAsNonRoot: true
seccompProfile:
  type: RuntimeDefault
{{- end }}

{{- define "er-platform.containerSecurityContext" -}}
allowPrivilegeEscalation: false
capabilities:
  drop: ["ALL"]
{{- end }}

{{/* The image for one half of one colour: (dict "root" $ "spec" $spec "half" "api").

     Each colour pins its own digests so a cutover can deploy the new image into
     the inactive colour while the live one keeps the digest it is already
     serving. That is the whole reason this is per-colour and not one
     `images.api`: a single shared value would re-render BOTH Deployments on
     every upgrade, which restarts the colour currently taking traffic — the
     outage the mechanism exists to remove.

     Falls back to `images.api`/`images.web` when a colour pins nothing, so an
     install that does not care about colours (kind, a developer namespace)
     needs no colour values at all and behaves exactly as before. */}}
{{- define "er-platform.colorImage" -}}
{{- $base := index .root.Values.images .half -}}
{{- $pin := index .spec .half -}}
{{- $image := dict
      "repository" $base.repository
      "tag" (default $base.tag $pin.tag)
      "digest" (default $base.digest $pin.digest) -}}
{{- include "er-platform.image" (dict "root" .root "image" $image) -}}
{{- end }}

{{/* One registry feeds both Terraform identities and this chart. Unknown
     namespaces have no AWS-enrolled runner orgs. The fallback er-runner has
     no lake data grants. An operator enrolls an org by review, not by a job
     parameter or a user-controlled environment value. */}}
{{- define "er-platform.tenantRunners" -}}
{{- $registry := .Files.Get "tenant-runners.json" | mustFromJson -}}
{{- $environment := index $registry .Values.environment | default dict -}}
{{- index $environment .Release.Namespace | default dict | toJson -}}
{{- end -}}

{{/* The `aws:PrincipalArn` pattern an S3 connection's trust policy accepts
     (#1662): every role this environment names er-<env>-*, the account's
     guard denies keeping other environments from minting one that matches. */}}
{{- define "er-platform.connectionPrincipalArnLike" -}}
{{- if .Values.erserver.connectionPrincipal.enabled -}}
arn:aws:iam::{{ .Values.erserver.awsAccountId }}:role/er-{{ .Values.environment }}-*
{{- end -}}
{{- end -}}

{{- define "er-platform.exportReadRoles" -}}
{{- $roles := dict -}}
{{- range $org, $prefix := include "er-platform.tenantRunners" . | fromJson -}}
{{- $hash := printf "%s/%s" $.Release.Namespace $org | sha256sum | trunc 20 -}}
{{- $_ := set $roles $org (dict "role" (printf "arn:aws:iam::%s:role/er-%s-export-%s" $.Values.erserver.awsAccountId $.Values.environment $hash) "prefix" $prefix) -}}
{{- end -}}
{{- $roles | toJson -}}
{{- end -}}

{{/* The deployment's model key for unattended AI work (#1613), for the two
     processes that need it — er-api and er-dispatcher — and for nothing else
     that shares erserverEnv (the cron and migrate jobs never call a model).
     er-api hands it to an ai_review pod in that attempt's work order; the
     dispatcher only checks it is there before launching one. It is the SAME
     secret key the web app reads, so the two never disagree about whether AI
     is available: one value to set, one to rotate. `optional` because a
     deployment without AI is a real one — the key is absent, the job refuses
     naming this variable, and nothing else changes. Never in the task
     template, which carries no secret by design. */}}
{{/* The self-serve provisioning profile (#1722) from `erserver.provision`, a
     map of variable -> value; nothing when it is empty. On er-api and the
     dispatcher only: the cron, migrate and task pods never provision. A key
     outside `ER_PROVISION_*` fails the render rather than shipping. */}}
{{- define "er-platform.provisionEnv" -}}
{{- range $name, $value := .Values.erserver.provision }}
{{- if not (hasPrefix "ER_PROVISION_" $name) }}
{{- fail (printf "erserver.provision.%s: only ER_PROVISION_* variables belong in the provisioning profile" $name) }}
{{- end }}
- name: {{ $name }}
  value: {{ $value | toString | quote }}
{{- end }}
{{- end }}

{{- define "er-platform.anthropicEnv" -}}
- name: ER_ANTHROPIC_API_KEY
  valueFrom:
    secretKeyRef:
      name: er-erweb-env
      key: ANTHROPIC_API_KEY
      optional: true
{{- end }}

{{/* The AI provider for the two er-server processes (#1814; values.yaml `ai`).
     er-api calls the model for the interactive operations and builds the
     `adjudicate` pod's work order. The dispatcher's `prepare` checks the
     deployment can run unattended AI before it launches that pod. Both read
     the provider, so both get it, and nothing else that shares erserverEnv
     does. The task pod is not given it: its configuration arrives in the
     work order, and its credential is its own Pod Identity. Empty `provider`
     renders nothing. */}}
{{- define "er-platform.aiEnv" -}}
{{- with .Values.ai.provider }}
- name: ER_AI_PROVIDER
  value: {{ . | quote }}
{{- if eq . "bedrock" }}
- name: ER_AI_BEDROCK_MODEL
  value: {{ required "ai.model is required when ai.provider is bedrock" $.Values.ai.model | quote }}
{{- end }}
{{- end }}
{{- end }}

{{/* Shared provider and assistant model for the Rust browser listener and the BFF. */}}
{{- define "er-platform.browserAiEnv" -}}
{{- with .Values.ai.provider }}
- name: ERWEB_AI_PROVIDER
  value: {{ . | quote }}
{{- if eq . "bedrock" }}
- name: ERWEB_ASSISTANT_MODEL
  value: {{ required "ai.model is required when ai.provider is bedrock" $.Values.ai.model | quote }}
{{- end }}
{{- end }}
{{- end }}

{{- define "er-platform.webAiEnv" -}}
{{- include "er-platform.browserAiEnv" . }}
{{- if eq .Values.ai.provider "bedrock" }}
- name: ERWEB_ENRICH_MODEL
  value: {{ .Values.ai.model | quote }}
{{- end }}
{{- end }}
