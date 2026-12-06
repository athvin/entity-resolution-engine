# Cost attribution in prod (#1331), the twin of envs/dev/cost-roll.tf (#667):
# the `er-cost-roll` CronJob — `er-server cost-roll` on the prod er-api
# ServiceAccount — reads the CUR through Athena and publishes five aggregate
# scalars with Environment=prod, charted on the account's er-cost dashboard. The CUR, the
# `er-cost` workgroup and its results bucket are account-wide (core/), so the
# policy is the same; only the role and the alarm names and dimension differ.
#
# The policy is read-only on billing data and write-only to one metric
# namespace:
#   - Athena: start/read queries in the `er-cost` workgroup only. That
#     workgroup enforces its own result location and a 10 GiB scan cap, so a
#     query can neither redirect output nor bill a full-table scan.
#   - Glue: read the `er_cur` database and its tables (the schema Athena plans
#     against).
#   - S3: read the CUR export bucket; read and write the workgroup's results
#     prefix (Athena writes results as the caller).
#   - CloudWatch: PutMetricData, conditioned on the `ER/Cost` namespace.
# The buckets are SSE-S3 (core/athena.tf, core/cur.tf), so no KMS grant.

locals {
  cost_account       = data.aws_caller_identity.current.account_id
  cost_cur_bucket    = "er-cur-${local.cost_account}"
  cost_result_bucket = "er-athena-results-${local.cost_account}"
}

data "aws_iam_policy_document" "er_api_cost_roll" {
  statement {
    sid       = "AthenaCostWorkgroup"
    actions   = ["athena:StartQueryExecution", "athena:GetQueryExecution", "athena:GetQueryResults", "athena:GetWorkGroup"]
    resources = ["arn:aws:athena:us-east-2:${local.cost_account}:workgroup/er-cost"]
  }
  statement {
    sid     = "GlueCurCatalog"
    actions = ["glue:GetDatabase", "glue:GetTable", "glue:GetTables", "glue:GetPartition", "glue:GetPartitions"]
    resources = [
      "arn:aws:glue:us-east-2:${local.cost_account}:catalog",
      "arn:aws:glue:us-east-2:${local.cost_account}:database/er_cur",
      "arn:aws:glue:us-east-2:${local.cost_account}:table/er_cur/*",
    ]
  }
  statement {
    sid       = "CurRead"
    actions   = ["s3:GetObject", "s3:ListBucket", "s3:GetBucketLocation"]
    resources = ["arn:aws:s3:::${local.cost_cur_bucket}", "arn:aws:s3:::${local.cost_cur_bucket}/*"]
  }
  statement {
    sid     = "AthenaResults"
    actions = ["s3:GetObject", "s3:PutObject", "s3:ListBucket", "s3:GetBucketLocation", "s3:AbortMultipartUpload"]
    resources = [
      "arn:aws:s3:::${local.cost_result_bucket}",
      "arn:aws:s3:::${local.cost_result_bucket}/q/*",
    ]
  }
  statement {
    sid       = "CostMetrics"
    actions   = ["cloudwatch:PutMetricData"]
    resources = ["*"]
    condition {
      test     = "StringEquals"
      variable = "cloudwatch:namespace"
      values   = ["ER/Cost"]
    }
  }
}

resource "aws_iam_role_policy" "er_api_cost_roll" {
  name   = "er-prod-api-cost-roll"
  role   = aws_iam_role.er_api_pod.id
  policy = data.aws_iam_policy_document.er_api_cost_roll.json
}

# --- The five roll-up scalars are charted, not alarmed (#1637) ----------------
# They were five alarms. All five are monthly business signals rather than
# incidents: no customer notices a tenant's share of spend or a stale CUR line,
# and one of them (MaxTenantSpendShare) is 1.0 by construction while there is
# one tenant, so it sat in ALARM from its first roll. The series and the old
# thresholds are on the account's `er-cost` dashboard (envs/core/cost-dashboard.tf),
# which draws dev and prod side by side.
