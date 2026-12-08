# Separate product, same AWS account and dev cluster. Bootstrap IAM stays platform-owned.
module "duckfleet_ci" {
  source            = "../../modules/duckfleet-ci"
  cluster_arn       = module.eks.cluster_arn
  oidc_provider_arn = data.aws_iam_openid_connect_provider.github.arn
}

# Keep the former demo's access logs under their existing expiration policy.
provider "aws" {
  alias               = "duckfleet_exposure"
  region              = "us-east-2"
  allowed_account_ids = ["797781631727"]
  default_tags {
    tags = { Project = "duckfleet", Environment = "dev", ManagedBy = "terraform" }
  }
}

module "duckfleet_demo_exposure" {
  source      = "git::https://github.com/athvin/duck-fleet.git//infra/terraform/exposure/resources?ref=1091624b0695e97f530e5d5b8cace153fd09ea34"
  providers   = { aws = aws.duckfleet_exposure }
  account     = data.aws_caller_identity.current.account_id
  region      = data.aws_region.current.region
  namespaces  = ["duckfleet-demo"]
  waf_enabled = false
}
