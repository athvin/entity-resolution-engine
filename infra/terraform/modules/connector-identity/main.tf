# The connector identity (#1848, #1858): the ONE role that may assume a
# customer's role, and so the one principal a customer's trust policy names.
#
# Every S3 connection call that reaches into a customer's account goes through
# it: the connection test, the ingress poll and the result-delivery push. The
# process holding it is the dispatcher, bound through its `er-dispatcher`
# ServiceAccount. Why there, and why the session is tag-free:
#
#   - Tag-free, because EKS Pod Identity's session tags are TRANSITIVE. A role
#     chain from a tagged session carries them into the customer AssumeRole,
#     and STS then also demands `sts:TagSession`. CloudTrail on #1848 shows it
#     refusing exactly that, whatever the customer's trust allowed. With
#     `disable_session_tags` the chained call is a plain AssumeRole, so the
#     customer's trust policy is the standard one: this role's ARN,
#     `sts:AssumeRole`, `StringEquals sts:ExternalId`.
#   - Tenant runner roles cannot go tag-free: their trust conditions on
#     `aws:RequestTag/*` (modules/tenant-runner). Nor may they hold this grant
#     at all, since a tenant pod evaluates tenant SQL.
#   - The dispatcher's role held only this statement (verified live,
#     2026-12-08: `iam list-role-policies` → `assume-customer-roles`, nothing
#     attached), so nothing it does depends on session tags. It never
#     evaluates tenant SQL (control tasks are engine-free), and it serves no
#     internet traffic. Its Role creates Jobs, so it can already run a pod
#     under any ServiceAccount in its namespace. A separate connector pod
#     would add a Deployment without shrinking what a dispatcher reaches.
terraform {
  required_version = ">= 1.11"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0"
    }
  }
}

variable "environment" { type = string }
variable "cluster_name" { type = string }
variable "region" { type = string }
# This account: the assume statement refuses a role in it, so a
# tenant-supplied role ARN can never point the connector at one of our own
# roles, including any that trusts the account root.
variable "account_id" { type = string }
# The namespaces whose dispatcher holds the connector identity. Pod Identity
# has no wildcard, so a dev namespace joins by name.
variable "namespaces" { type = set(string) }
variable "service_account" {
  type    = string
  default = "er-dispatcher"
}
# The lake bucket and its key. Result delivery stages each artifact there
# under the tenant's own prefix (`<prefix>exports/delivery-<id>.<ext>`), and
# the connector reads it back to copy it to the customer.
variable "staging_bucket_arn" { type = string }
variable "staging_kms_key_arn" { type = string }

locals {
  name = "er-${var.environment}-connector-pod"

  # #1766's statement, unchanged: AssumeRole only, on a role in ANOTHER
  # account, only when the call carries an external id. Defined here and
  # nowhere else, so no other role can be handed it by reference.
  assume_customer_roles = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Sid      = "AssumeCustomerRolesWithExternalId"
      Effect   = "Allow"
      Action   = "sts:AssumeRole"
      Resource = "arn:aws:iam::*:role/*"
      Condition = {
        Null            = { "sts:ExternalId" = "false" }
        StringNotEquals = { "aws:ResourceAccount" = var.account_id }
      }
    }]
  })

  # Read-only, and only the delivery staging keys: never the lake data, and
  # never an export a person downloads.
  read_delivery_staging = jsonencode({
    Version = "2012-10-17"
    Statement = [
      {
        Sid      = "ReadDeliveryStaging"
        Effect   = "Allow"
        Action   = "s3:GetObject"
        Resource = "${var.staging_bucket_arn}/*/exports/delivery-*"
      },
      {
        Sid      = "LakeKeyViaS3"
        Effect   = "Allow"
        Action   = "kms:Decrypt"
        Resource = var.staging_kms_key_arn
        # S3 Bucket Keys use the bucket ARN as the encryption context; direct
        # KMS use is not granted.
        Condition = { StringEquals = {
          "kms:ViaService"                   = "s3.${var.region}.amazonaws.com"
          "kms:EncryptionContext:aws:s3:arn" = var.staging_bucket_arn
        } }
      }
    ]
  })
}

resource "aws_iam_role" "connector" {
  name = local.name
  # No condition on request tags: the association below issues tag-free
  # sessions, so a tag condition would refuse every one of them.
  assume_role_policy = jsonencode({
    Version = "2012-10-17"
    Statement = [{
      Effect    = "Allow"
      Principal = { Service = "pods.eks.amazonaws.com" }
      Action    = ["sts:AssumeRole", "sts:TagSession"]
    }]
  })

  tags = {
    Name        = local.name
    Environment = var.environment
  }

  # A customer's trust policy names this role's ARN, and IAM resolves that ARN
  # to the role's unique id when the customer saves it. A recreated role gets a
  # new id, and every customer's trust would keep the dead one: each would have
  # to re-save their policy. So this role is never destroyed by a plan.
  lifecycle {
    prevent_destroy = true
  }
}

resource "aws_iam_role_policy" "assume_customer_roles" {
  name   = "assume-customer-roles"
  role   = aws_iam_role.connector.id
  policy = local.assume_customer_roles
}

resource "aws_iam_role_policy" "read_delivery_staging" {
  name   = "read-delivery-staging"
  role   = aws_iam_role.connector.id
  policy = local.read_delivery_staging
}

resource "aws_eks_pod_identity_association" "connector" {
  for_each             = var.namespaces
  cluster_name         = var.cluster_name
  namespace            = each.value
  service_account      = var.service_account
  role_arn             = aws_iam_role.connector.arn
  disable_session_tags = true
}

output "role_arn" {
  description = "The connector role: the Principal.AWS a customer's trust policy names."
  value       = aws_iam_role.connector.arn
}

# For this module's tests only. These are the documents as attached, not
# documents to attach anywhere else: no other role may carry them.
output "test_only_attached_policies" {
  value = {
    assume_customer_roles = local.assume_customer_roles
    read_delivery_staging = local.read_delivery_staging
  }
}
