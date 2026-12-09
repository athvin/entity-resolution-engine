# Bedrock: the permission to invoke Claude, for every dev identity that calls a
# model (#1814).
#
# A model needs two halves, and only this one is per environment:
#
#   1. MODEL ACCESS, which is the account accepting Anthropic's terms. It is
#      account-wide, so it lives in envs/core/bedrock.tf and serves dev and
#      prod alike.
#
#   2. PERMISSION, which is this file: the IAM letting a pod invoke Claude,
#      delivered by the Pod Identity associations in pod_identity.tf.
#
# WHICH IDENTITIES call a model:
#
#   er-dev-api-pod     er-server's interactive AI operations (#1614, #1617,
#                      #1618, #1717, #1718), and the BFF web container's
#                      assistant, because both containers share the pod and so
#                      its ServiceAccount (deployment-web-api.yaml).
#   er-dev-runner-pod  the unattended `ai_review` job. Its model calls happen in
#   + tenant runners   the `adjudicate` TASK POD (dags/tasks.rs, AdjudicatePairs),
#                      which runs as `er-runner` or as the org's enrolled
#                      `er-runner-<hash>` (executor.rs, runner_service_account).
#                      On Bedrock that pod signs with its own Pod Identity.
#
# NOT the dispatcher. `ai_review`'s `prepare` and `settle` run there but only
# read configuration and write Postgres. It never calls a model, so its
# identity, the connector (er-dev-connector-pod), gets no Bedrock grant.
#
# The runner grant replaces an exposure rather than adding one. On the
# first-party API, er-api hands the deployment's Anthropic key to the same pod
# in its work order. That key is long-lived and valid from anywhere. Pod
# Identity credentials are short-lived and reach only Claude here.

variable "bedrock_inference_profile_prefixes" {
  description = <<-EOT
    Inference-profile id prefixes the pods may invoke, as IAM resource patterns.

    Cross-region profiles (`us.*`, `global.*`) are the only way to reach the
    current Claude models — there is no single-region endpoint for them — so the
    profile is what gets invoked, not the bare model.
  EOT
  type        = list(string)
  default     = ["us.anthropic.claude-*", "global.anthropic.claude-*"]
}

data "aws_caller_identity" "current" {}

# The region is pinned in the provider block (versions.tf), not a variable. The
# pods call Bedrock in the same region: the Pod Identity webhook injects
# AWS_REGION=us-east-2 into every container of an associated pod (read on er-dev
# `ci`, 2026-12-06), and the profile ARNs below are only valid in that region.
data "aws_region" "current" {}

data "aws_iam_policy_document" "bedrock_invoke" {
  # The profile is what the application names when it calls the model.
  statement {
    sid    = "InvokeClaudeInferenceProfiles"
    effect = "Allow"

    actions = [
      "bedrock:InvokeModel",
      "bedrock:InvokeModelWithResponseStream",
      "bedrock:Converse",
      "bedrock:ConverseStream",
    ]

    resources = [
      for prefix in var.bedrock_inference_profile_prefixes :
      "arn:aws:bedrock:${data.aws_region.current.region}:${data.aws_caller_identity.current.account_id}:inference-profile/${prefix}"
    ]
  }

  # A cross-region profile routes the request to whichever region has capacity,
  # and Bedrock authorizes the FOUNDATION MODEL in the region it lands in — so
  # this statement cannot be pinned to one region without the call failing
  # exactly when the profile does its job. The region wildcard is scoped to
  # Anthropic models in return, which is the trade worth making.
  statement {
    sid    = "InvokeClaudeFoundationModelsWhereverTheProfileRoutes"
    effect = "Allow"

    actions = [
      "bedrock:InvokeModel",
      "bedrock:InvokeModelWithResponseStream",
    ]

    resources = ["arn:aws:bedrock:*::foundation-model/anthropic.claude-*"]
  }

  # Read-only discovery, so the application can resolve a model id rather than
  # carry a hardcoded one.
  statement {
    sid       = "DiscoverModels"
    effect    = "Allow"
    actions   = ["bedrock:ListFoundationModels", "bedrock:GetFoundationModel"]
    resources = ["*"]
  }
}

resource "aws_iam_role_policy" "bedrock_invoke" {
  name   = "invoke-claude"
  role   = aws_iam_role.er_api_pod.id
  policy = data.aws_iam_policy_document.bedrock_invoke.json
}

# The shared fallback runner, which every unenrolled org's task pod runs as.
# pod_identity.tf binds it in `ci` for this reason. Enrolled orgs' runner roles
# get the same document through the tenant_runners module (tenant_runners.tf).
resource "aws_iam_role_policy" "er_runner_bedrock_invoke" {
  name   = "invoke-claude"
  role   = aws_iam_role.er_runner_pod.id
  policy = data.aws_iam_policy_document.bedrock_invoke.json
}
