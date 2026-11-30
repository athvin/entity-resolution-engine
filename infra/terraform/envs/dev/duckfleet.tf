# Separate product, same AWS account and dev cluster. Bootstrap IAM stays platform-owned.
module "duckfleet_ci" {
  source            = "../../modules/duckfleet-ci"
  cluster_arn       = module.eks.cluster_arn
  oidc_provider_arn = data.aws_iam_openid_connect_provider.github.arn
}

# This operator stack owns the public demo's logging and WAF. Keep its account
# boundary and cost tags independent from the namespace deployment identity.
provider "aws" {
  alias               = "duckfleet_exposure"
  region              = "us-east-2"
  allowed_account_ids = ["797781631727"]
  default_tags {
    tags = { Project = "duckfleet", Environment = "dev", ManagedBy = "terraform" }
  }
}

module "duckfleet_demo_exposure" {
  source      = "git::https://github.com/athvin/duck-fleet.git//infra/terraform/exposure/resources?ref=ecbb102120c4630aa1e61e7c4f893a1cd86a4430"
  providers   = { aws = aws.duckfleet_exposure }
  account     = data.aws_caller_identity.current.account_id
  region      = data.aws_region.current.region
  namespaces  = ["duckfleet-demo"]
  waf_enabled = true
}

output "duckfleet_demo_waf_acl_arn" {
  description = "Regional ACL to associate with the duckfleet-demo Ingress on er-dev."
  value       = module.duckfleet_demo_exposure.waf_acl_arn
}
