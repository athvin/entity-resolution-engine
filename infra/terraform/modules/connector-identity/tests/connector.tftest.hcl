mock_provider "aws" {}

variables {
  environment         = "dev"
  cluster_name        = "er-dev"
  region              = "us-east-2"
  account_id          = "123456789012"
  namespaces          = ["ci", "dev-alice"]
  staging_bucket_arn  = "arn:aws:s3:::test-lake"
  staging_kms_key_arn = "arn:aws:kms:us-east-2:123456789012:key/test"
}

run "the_connector_identity" {
  command = plan

  assert {
    condition     = aws_iam_role.connector.name == "er-dev-connector-pod"
    error_message = "The role name is the recipe the chart derives the customer-facing ARN from."
  }
  assert {
    condition     = length(aws_eks_pod_identity_association.connector) == 2 && alltrue([for a in aws_eks_pod_identity_association.connector : a.disable_session_tags == true])
    error_message = "Every association must issue tag-free sessions: transitive Pod Identity tags make a customer AssumeRole need sts:TagSession (#1848)."
  }
  assert {
    condition     = alltrue([for a in aws_eks_pod_identity_association.connector : a.service_account == "er-dispatcher"])
    error_message = "The connector identity is the dispatcher's."
  }
  assert {
    condition     = !can(jsondecode(aws_iam_role.connector.assume_role_policy).Statement[0].Condition)
    error_message = "The trust must not condition on request tags; the sessions carry none."
  }
}

run "assume_is_one_statement_with_an_external_id_in_another_account" {
  command = plan

  assert {
    condition     = length(jsondecode(output.test_only_attached_policies.assume_customer_roles).Statement) == 1
    error_message = "One statement, nothing beside it."
  }
  assert {
    condition     = jsondecode(output.test_only_attached_policies.assume_customer_roles).Statement[0].Action == "sts:AssumeRole"
    error_message = "AssumeRole only: no TagSession, no SetSourceIdentity."
  }
  assert {
    condition     = jsondecode(output.test_only_attached_policies.assume_customer_roles).Statement[0].Condition == { Null = { "sts:ExternalId" = "false" }, StringNotEquals = { "aws:ResourceAccount" = "123456789012" } }
    error_message = "Only with an external id, and only on a role outside this account."
  }
}

run "staging_is_read_only_and_delivery_only" {
  command = plan

  assert {
    condition     = [for st in jsondecode(output.test_only_attached_policies.read_delivery_staging).Statement : st.Action] == ["s3:GetObject", "kms:Decrypt"]
    error_message = "The connector reads staged deliveries; it never writes or lists our bucket."
  }
  assert {
    condition     = jsondecode(output.test_only_attached_policies.read_delivery_staging).Statement[0].Resource == "arn:aws:s3:::test-lake/*/exports/delivery-*"
    error_message = "Only delivery staging under a tenant prefix: never the lake data or an export download."
  }
  assert {
    condition     = jsondecode(output.test_only_attached_policies.read_delivery_staging).Statement[1].Condition.StringEquals["kms:ViaService"] == "s3.us-east-2.amazonaws.com"
    error_message = "No direct KMS decryption."
  }
}
