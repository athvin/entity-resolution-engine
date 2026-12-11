# State lives in the account's shared S3 state bucket.
terraform {
  backend "s3" {
    bucket       = "er-terraform-state-797781631727"
    key          = "bootstrap/workspace-mail.tfstate"
    region       = "us-east-2"
    encrypt      = true
    use_lockfile = true
  }
}
