# Bedrock: the permission to invoke Claude, for every prod identity that calls a
# model (#1814). The same document, on the same identities, as
# envs/dev/bedrock.tf, which carries the reasoning. In short:
#
#   * Model access (the account's agreements and use-case form) is account-wide
#     and lives in envs/core/bedrock.tf. This file is only the IAM half.
#   * er-prod-api-pod: er-server's interactive AI operations and the BFF web
#     container, which shares the web-api pod's ServiceAccount.
#   * er-prod-runner-pod and the enrolled tenant runners (tenant_runners.tf):
#     the unattended `ai_review` job calls Claude from its `adjudicate` task pod.
#   * Not the dispatcher's identity (er-prod-connector-pod): it never calls a
#     model.
#
# Unlike dev, nothing new is bound here. Prod's `er-runner` has had its `app`
# association since pod_identity.tf was written.

variable "bedrock_inference_profile_prefixes" {
  description = <<-EOT
    Inference-profile id prefixes the pods may invoke, as IAM resource patterns.
    Cross-region profiles are the only way to reach the current Claude models,
    so the profile is what gets invoked, not the bare model.
  EOT
  type        = list(string)
  default     = ["us.anthropic.claude-*", "global.anthropic.claude-*"]
}

# The provider pins the region (versions.tf). The pods call Bedrock in it: the
# Pod Identity webhook injects AWS_REGION into every associated container, and
# the profile ARNs below are only valid in that region.
data "aws_region" "current" {}

data "aws_iam_policy_document" "bedrock_invoke" {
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

  # Bedrock authorizes the foundation model in whichever region the profile
  # routes to, so this cannot be pinned to one region; it is pinned to
  # Anthropic models instead.
  statement {
    sid    = "InvokeClaudeFoundationModelsWhereverTheProfileRoutes"
    effect = "Allow"

    actions = [
      "bedrock:InvokeModel",
      "bedrock:InvokeModelWithResponseStream",
    ]

    resources = ["arn:aws:bedrock:*::foundation-model/anthropic.claude-*"]
  }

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

resource "aws_iam_role_policy" "er_runner_bedrock_invoke" {
  name   = "invoke-claude"
  role   = aws_iam_role.er_runner_pod.id
  policy = data.aws_iam_policy_document.bedrock_invoke.json
}
