# The prod workload pods' AWS identities (§9.3, Pod Identity per the house rule
# — never IRSA, and there is no node-credential fallback to mask a mistake).
#
# Three roles, because there are three ServiceAccounts: `er-api` (the merged
# web+api pod), `er-dispatcher` (the claim loop and executor) and `er-runner`
# (one Kubernetes Job per task attempt). An EKS Pod Identity association binds ONE
# (cluster, namespace, service account) triple to ONE role, so every capability
# a pod needs has to land on that pod's single role — which is why SES and
# Bedrock contribute policies to `er-api` rather than defining roles of their
# own. envs/dev/pod_identity.tf carries the same note and the same shape.
#
# The difference from dev is the namespace list. Dev's two
# `*_pod_namespaces` variables default to `[]` because a dev namespace is
# created per developer by `scripts/dev_env.sh`, not by Terraform, and Pod
# Identity has no wildcard — so the list cannot be known. Prod has exactly one
# namespace, named by `local.app_namespace` in secrets.tf, so it is a literal
# here with no variable to set.

data "aws_caller_identity" "current" {}

data "aws_iam_policy_document" "pod_trust" {
  statement {
    effect  = "Allow"
    actions = ["sts:AssumeRole", "sts:TagSession"]

    principals {
      type        = "Service"
      identifiers = ["pods.eks.amazonaws.com"]
    }
  }
}

# --- er-api: the web+api pod -------------------------------------------------

resource "aws_iam_role" "er_api_pod" {
  name               = "er-prod-api-pod"
  assume_role_policy = data.aws_iam_policy_document.pod_trust.json

  tags = {
    Name = "er-prod-api-pod"
  }
}

resource "aws_eks_pod_identity_association" "er_api" {
  cluster_name    = module.eks.cluster_name
  namespace       = local.app_namespace
  service_account = "er-api"
  role_arn        = aws_iam_role.er_api_pod.arn
}

# This role's policy set is intentionally minimal, and the association above
# is the part that had to exist first: it is what makes the ServiceAccount's
# credential resolvable at all, and an absent association is a pod that fails
# to start with a credential error that reads like a bug. Capabilities then
# land as POLICIES on this one role, because Pod Identity binds one role per
# (cluster, namespace, ServiceAccount) triple. They are ses.tf's
# send-transactional-mail and bedrock.tf's invoke-claude (#1814), which
# er-runner below carries too.
#
# The dispatcher does NOT share this ServiceAccount: it has run as its own
# `er-dispatcher` since it left this pod (deployment-dispatcher.yaml), so it
# gets none of these policies. Its one AWS capability is below.

# --- er-runner: one Job per task attempt -------------------------------------

resource "aws_iam_role" "er_runner_pod" {
  name               = "er-prod-runner-pod"
  assume_role_policy = data.aws_iam_policy_document.pod_trust.json

  tags = {
    Name = "er-prod-runner-pod"
  }
}

# Compatibility identity for local/EFS-only orgs. It has no lake data grants;
# registered orgs receive prefix-scoped identities from tenant_runners.tf.
resource "aws_iam_role_policy" "er_runner_lake" {
  name   = "er-prod-runner-lake"
  role   = aws_iam_role.er_runner_pod.id
  policy = data.aws_iam_policy_document.lake_access.json
}

resource "aws_eks_pod_identity_association" "er_runner" {
  cluster_name    = module.eks.cluster_name
  namespace       = local.app_namespace
  service_account = "er-runner"
  role_arn        = aws_iam_role.er_runner_pod.arn
}

output "er_api_pod_role_arn" {
  description = "The role the er-api ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_api_pod.arn
}

output "er_runner_pod_role_arn" {
  description = "The role the er-runner ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_runner_pod.arn
}

# --- Assuming a customer's role (#1662) --------------------------------------
#
# envs/dev/pod_identity.tf carries the reasoning; this is the same statement on
# the same three roles. In short: an S3 connection is read by assuming the
# customer's role with its external id, from er-api (the connection test), the
# dispatcher (the ingress poll, #1606) and a runner (result delivery, #1607).
# Each role may call `sts:AssumeRole` on a role in another account, and only
# with an external id. The customer's trust policy trusts this account's root
# narrowed by `aws:PrincipalArn` to `role/er-prod-*`, which the PlatformAdmin
# and builder guards' DenyProdRoleMinting keeps out of a dev identity's reach.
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

# The dispatcher's first AWS identity, carrying the statement above and nothing
# else: it talks to Postgres and the Kubernetes API, and its lake and mail
# paths stay without AWS grants.
resource "aws_iam_role" "er_dispatcher_pod" {
  name               = "er-prod-dispatcher-pod"
  assume_role_policy = data.aws_iam_policy_document.pod_trust.json

  tags = {
    Name = "er-prod-dispatcher-pod"
  }
}

resource "aws_iam_role_policy" "er_dispatcher_assume_customer_roles" {
  name   = "assume-customer-roles"
  role   = aws_iam_role.er_dispatcher_pod.id
  policy = local.assume_customer_roles_policy
}

resource "aws_eks_pod_identity_association" "er_dispatcher" {
  cluster_name    = module.eks.cluster_name
  namespace       = local.app_namespace
  service_account = "er-dispatcher"
  role_arn        = aws_iam_role.er_dispatcher_pod.arn
}

output "er_dispatcher_pod_role_arn" {
  description = "The role the er-dispatcher ServiceAccount assumes via Pod Identity."
  value       = aws_iam_role.er_dispatcher_pod.arn
}
