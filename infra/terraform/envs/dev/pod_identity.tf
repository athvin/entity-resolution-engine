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
# only GetBucketLocation on the lake (plus Bedrock invoke, bedrock.tf, and the
# customer-role statement below). It cannot read, write or list lake objects. Registered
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
# Binding it also gives the pod this role's other two statements (bucket
# location, and the external-id-only customer-role assumption), which is
# exactly what prod's `er-runner` already holds.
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

# --- Assuming a customer's role (#1662) --------------------------------------
#
# An S3 connection (#1604) is read by assuming the CUSTOMER's role with the
# connection's external id, the AWS pattern for a third party reaching into a
# customer's account. Three processes do it, each under its own Pod Identity
# role: er-api's connection test, the dispatcher's ingress poll (#1606) and a
# runner's result delivery (#1607). Each role gets this one statement for it
# and nothing else:
#
#   - `sts:AssumeRole` only: no TagSession, no SetSourceIdentity;
#   - on a role in ANOTHER account. `aws:ResourceAccount` excludes this one, so
#     a tenant-supplied role ARN can never point this system at one of its own
#     roles, including any that trusts the account root;
#   - only when the call carries an external id (`Null` on `sts:ExternalId`).
#
# The customer's trust policy is the other half. It trusts this account's
# root, narrowed by `aws:PrincipalArn` to `role/er-dev-*`: the chart's
# ER_CONNECTION_PRINCIPAL_ARN_LIKE, served at GET …/connections/aws-principal.
# That is the idiom envs/core/ci-terraform.tf's ProdAdmin break-glass trust
# uses, for the same reason: one stable principal across three roles, and no
# role ARN for a customer to paste that IAM would later resolve to a dangling
# unique id.
locals {
  assume_customer_roles_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Sid      = "AssumeCustomerRolesWithExternalId"
      Effect   = "Allow"
      Action   = "sts:AssumeRole"
      Resource = "arn:aws:iam::*:role/*"
      Condition = {
        Null            = { "sts:ExternalId" = "false" }
        StringNotEquals = { "aws:ResourceAccount" = data.aws_caller_identity.current.account_id }
      }
    }]
  })
}

resource "aws_iam_role_policy" "er_api_assume_customer_roles" {
  name   = "assume-customer-roles"
  role   = aws_iam_role.er_api_pod.id
  policy = local.assume_customer_roles_policy
}

resource "aws_iam_role_policy" "er_runner_assume_customer_roles" {
  name   = "assume-customer-roles"
  role   = aws_iam_role.er_runner_pod.id
  policy = local.assume_customer_roles_policy
}

# The dispatcher has had its own ServiceAccount since it left the web-api pod
# (deployment-dispatcher.yaml) and no AWS identity at all, so the ingress poll
# that runs in it had no credential to assume a customer's role with. This role
# carries the statement above and nothing else: the dispatcher talks to
# Postgres and the Kubernetes API, and its lake and mail paths stay without AWS
# grants. Bound where er-api is, because the two are one deployment's two
# processes.
resource "aws_iam_role" "er_dispatcher_pod" {
  name               = "er-dev-dispatcher-pod"
  assume_role_policy = data.aws_iam_policy_document.er_api_pod_trust.json

  tags = {
    Name        = "er-dev-dispatcher-pod"
    Environment = "dev"
  }
}

resource "aws_iam_role_policy" "er_dispatcher_assume_customer_roles" {
  name   = "assume-customer-roles"
  role   = aws_iam_role.er_dispatcher_pod.id
  policy = local.assume_customer_roles_policy
}

resource "aws_eks_pod_identity_association" "er_dispatcher" {
  for_each = toset(distinct(concat(["ci"], var.er_api_pod_namespaces)))

  cluster_name    = module.eks.cluster_name
  namespace       = each.value
  service_account = "er-dispatcher"
  role_arn        = aws_iam_role.er_dispatcher_pod.arn
}

output "er_dispatcher_pod_role_arn" {
  description = "The role the er-dispatcher ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_dispatcher_pod.arn
}
