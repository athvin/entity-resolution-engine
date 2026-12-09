# The `er-api` pod's AWS identity.
#
# §9.3 gives the web+api Deployment one ServiceAccount — `er-api`, shared by the
# `er-api` and `er-web` containers (`deployment-web-api.yaml`). An EKS Pod
# Identity association binds ONE (cluster, namespace, service account) triple to
# ONE role, so every capability that pod needs has to land on the same role.
# SES used to define its own `er-dev-mail` role and its own association; adding
# Bedrock the same way would have been a second association for the same triple,
# which is not a thing. So the role lives here and each capability contributes a
# policy to it.
#
# `er_api_pod_namespaces` is the SES `mail_pod_namespaces` generalised, for the
# same reason it was per-namespace before: a dev namespace is created per
# developer by `scripts/dev_env.sh`/Helm, not by Terraform, and Pod Identity has
# no wildcard. A developer who wants real AWS-backed mail or AI adds their
# namespace; everyone else runs `ER_MAIL_BACKEND=log` with AI disabled and needs
# no AWS at all.

variable "er_api_pod_namespaces" {
  description = <<-EOT
    Namespaces whose `er-api` ServiceAccount gets an AWS identity (SES send +
    Bedrock invoke, whichever are enabled).

    Empty by default, and that is the honest default — see the note above.
    Prod has one fixed namespace, so this becomes a one-element list there.
  EOT
  type        = list(string)
  default     = []
}

data "aws_iam_policy_document" "er_api_pod_trust" {
  statement {
    effect  = "Allow"
    actions = ["sts:AssumeRole", "sts:TagSession"]

    principals {
      type        = "Service"
      identifiers = ["pods.eks.amazonaws.com"]
    }
  }
}

resource "aws_iam_role" "er_api_pod" {
  name               = "er-dev-api-pod"
  assume_role_policy = data.aws_iam_policy_document.er_api_pod_trust.json

  tags = {
    Name        = "er-dev-api-pod"
    Environment = "dev"
  }
}

# `ci` is the shared dev deployment, created by the deploy rather than per
# developer, so it is always bound: its er-api must assume the tenant export
# readers (#1240) to serve an S3-backed export. A developer namespace still
# joins only by `er_api_pod_namespaces`.
resource "aws_eks_pod_identity_association" "er_api" {
  for_each = toset(distinct(concat(["ci"], var.er_api_pod_namespaces)))

  cluster_name    = module.eks.cluster_name
  namespace       = each.value
  service_account = "er-api"
  role_arn        = aws_iam_role.er_api_pod.arn
}

output "er_api_pod_role_arn" {
  description = "The role the er-api ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_api_pod.arn
}

# The fallback runner identity keeps existing associations stable, but has
# only GetBucketLocation on the lake (plus Bedrock invoke, bedrock.tf). It
# cannot read, write or list lake objects, and it cannot assume a customer's
# role: only the connector identity below can. Registered
# orgs use the distinct identities in tenant_runners.tf; the chart and executor
# select them from the same registry and the authoritative task org.
# Local/EFS-only orgs need no AWS lake grants and keep the fallback account.

variable "er_runner_pod_namespaces" {
  description = <<-EOT
    Namespaces whose `er-runner` ServiceAccount gets an AWS identity (bucket
    location and Bedrock invoke, no lake objects; tenant lake access is
    registered in tenant_runners.tf). `ci` is always bound in addition.

    Empty by default, like `er_api_pod_namespaces` and for the same reason.
  EOT
  type        = list(string)
  default     = []
}

resource "aws_iam_role" "er_runner_pod" {
  name               = "er-dev-runner-pod"
  assume_role_policy = data.aws_iam_policy_document.er_api_pod_trust.json

  tags = {
    Name        = "er-dev-runner-pod"
    Environment = "dev"
  }
}

# Retain the policy address while removing all bucket-wide data grants.
resource "aws_iam_role_policy" "er_runner_lake" {
  name   = "er-dev-runner-lake"
  role   = aws_iam_role.er_runner_pod.id
  policy = data.aws_iam_policy_document.lake_access.json
}

# `ci` is always bound, as it is for er-api above and as prod's `app` is: an
# unenrolled org's `ai_review` calls Claude from its `adjudicate` task pod,
# which runs as `er-runner` (#1814, bedrock.tf). Unbound, that pod has no
# credential at all and the shared deployment's unattended review cannot run.
# Binding it also gives the pod this role's bucket-location statement, which
# is exactly what prod's `er-runner` already holds.
resource "aws_eks_pod_identity_association" "er_runner" {
  for_each = toset(distinct(concat(["ci"], var.er_runner_pod_namespaces)))

  cluster_name    = module.eks.cluster_name
  namespace       = each.value
  service_account = "er-runner"
  role_arn        = aws_iam_role.er_runner_pod.arn
}

output "er_runner_pod_role_arn" {
  description = "The role the er-runner ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_runner_pod.arn
}

# --- The connector: the one identity that assumes a customer's role -------
#
# An S3 connection reaches into the CUSTOMER's account by assuming their role
# with the connection's external id (#1662). Every such call — the connection
# test, the ingress poll (#1606) and the result-delivery push (#1607) — runs
# in the dispatcher under one tag-free identity, `er-dev-connector-pod`, and no
# other role here may assume a customer's role (#1848, #1858).
# modules/connector-identity carries the reasoning: why tag-free (transitive
# Pod Identity tags made STS demand sts:TagSession on every customer
# AssumeRole, per #1848's CloudTrail), and why the dispatcher.
#
# The customer's trust policy is the plain standard: `Principal.AWS` is this
# role's ARN, `Action` is `sts:AssumeRole`, conditioned on
# `StringEquals sts:ExternalId`. The chart derives the ARN, and er-api serves
# it at GET …/connections/aws-principal.
#
# Bound where er-api is, because the two are one deployment's two processes.
module "connector_identity" {
  source              = "../../modules/connector-identity"
  environment         = "dev"
  region              = "us-east-2"
  cluster_name        = module.eks.cluster_name
  account_id          = data.aws_caller_identity.current.account_id
  namespaces          = toset(distinct(concat(["ci"], var.er_api_pod_namespaces)))
  staging_bucket_arn  = module.lake.bucket_arn
  staging_kms_key_arn = module.lake.kms_key_arn
}

# The dispatcher's association moves into the module and updates in place
# (role, and tag-free sessions). It is not recreated, so the dispatcher's
# credential never stops resolving. Its old role, `er-dev-dispatcher-pod`,
# held only the customer-role statement and is removed.
moved {
  from = aws_eks_pod_identity_association.er_dispatcher
  to   = module.connector_identity.aws_eks_pod_identity_association.connector
}

output "connector_pod_role_arn" {
  description = "The connector role: the Principal.AWS an S3 connection's trust policy names."
  value       = module.connector_identity.role_arn
}
