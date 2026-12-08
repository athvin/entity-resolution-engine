mock_provider "aws" {
  mock_data "aws_availability_zones" {
    defaults = { names = ["us-east-2a", "us-east-2b", "us-east-2c"] }
  }
}
# The rule test exercises routing after ACM validation.
override_resource {
  target          = aws_acm_certificate.edge
  override_during = plan
  values = {
    arn                       = "arn:aws:acm:us-east-2:123456789012:certificate/12345678-1234-1234-1234-123456789012"
    domain_validation_options = []
  }
}
mock_provider "cloudflare" {}
mock_provider "random" {}

override_resource {
  target          = aws_lb_target_group.browser
  override_during = plan
  values          = { arn = "arn:aws:elasticloadbalancing:us-east-2:123456789012:targetgroup/browser/0123456789abcdef" }
}
override_resource {
  target          = aws_lb_target_group.web
  override_during = plan
  values          = { arn = "arn:aws:elasticloadbalancing:us-east-2:123456789012:targetgroup/web/fedcba9876543210" }
}

run "workspace_browser_routes" {
  command = plan
  plan_options {
    target = [aws_lb_listener_rule.browser_api, aws_lb_listener_rule.browser_assets]
  }

  assert {
    condition = alltrue([
      for rule in aws_lb_listener_rule.browser_api : one(rule.action).target_group_arn == aws_lb_target_group.browser.arn
      ]) && {
      for group in one(one(aws_lb_listener_rule.browser_assets.action).forward).target_group : group.arn => group.weight
      } == {
      (aws_lb_target_group.browser.arn) = 100
      (aws_lb_target_group.web.arn)     = 0
    }
    error_message = "The dedicated data paths and all immutable asset requests must reach the Rust browser target."
  }

  assert {
    condition = alltrue([
      for key, rule in aws_lb_listener_rule.browser_api :
      toset(flatten([for c in rule.condition : [for h in c.host_header : tolist(h.values)]])) == toset([var.edge_domain]) &&
      toset(flatten([for c in rule.condition : [for m in c.http_request_method : tolist(m.values)]])) == (
        key == "reads" ? toset(["GET", "HEAD"]) : toset(["POST"])
      )
    ])
    error_message = "Browser reads require GET or HEAD on the website hostname. Logout requires POST."
  }

  assert {
    condition = alltrue([
      for path, accepted in {
        "/app-api/auth/session"                       = true
        "/app-api/orgs/acme/browser-context"          = true
        "/app-api/orgs/acme/record-usage"             = true
        "/app-api/orgs/acme/datasets"                 = true
        "/app-api/orgs/acme/datasets/orders/metrics"  = true
        "/app-api/orgs/acme/datasets/orders/config"   = true
        "/app-api/orgs/acme/datasets/orders/sources"  = false
        "/app-api/orgs/acme/datasets/orders"          = false
        "/app-api/orgs/acme/datasets/orders/config/x" = false
        "/app-api/auth/logout"                        = false
        "/api/orgs/acme/datasets"                     = false
        "/acme/settings/usage"                        = false
        "/v1/orgs/acme"                               = false
        } : anytrue([
          for pattern in flatten([for c in aws_lb_listener_rule.browser_api["reads"].condition : [
            for p in c.path_pattern : tolist(p.regex_values)
          ]]) : can(regex(pattern, path))
      ]) == accepted
    ])
    error_message = "The Rust read paths must match the published browser adapter's exact resource list."
  }

  assert {
    condition = toset(flatten([for c in aws_lb_listener_rule.browser_api["logout"].condition : [
      for p in c.path_pattern : tolist(p.regex_values)
    ]])) == toset(["^/app-api/auth/logout$"])
    error_message = "The website can forward only the dedicated logout POST to this adapter."
  }
}
