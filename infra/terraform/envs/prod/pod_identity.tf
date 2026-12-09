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
# gets none of these policies. Its identity is the connector, below.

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

# --- The connector: the one identity that assumes a customer's role -------
#
# envs/dev/pod_identity.tf and modules/connector-identity carry the reasoning;
# this is the same identity. Every call into a customer's account (the
# connection test, the ingress poll #1606, the result-delivery push #1607)
# runs in the dispatcher as `er-prod-connector-pod`, tag-free. No other role
# here may assume a customer's role (#1848, #1858). A customer's trust policy
# names this role's ARN with `StringEquals sts:ExternalId`.
module "connector_identity" {
  source              = "../../modules/connector-identity"
  environment         = "prod"
  region              = "us-east-2"
  cluster_name        = module.eks.cluster_name
  account_id          = data.aws_caller_identity.current.account_id
  namespaces          = [local.app_namespace]
  staging_bucket_arn  = module.lake.bucket_arn
  staging_kms_key_arn = module.lake.kms_key_arn
}

# The dispatcher's association moves into the module and updates in place;
# `er-prod-dispatcher-pod`, which held only the customer-role statement, goes.
moved {
  from = aws_eks_pod_identity_association.er_dispatcher
  to   = module.connector_identity.aws_eks_pod_identity_association.connector["app"]
}

output "connector_pod_role_arn" {
  description = "The connector role: the Principal.AWS an S3 connection's trust policy names."
  value       = module.connector_identity.role_arn
}
