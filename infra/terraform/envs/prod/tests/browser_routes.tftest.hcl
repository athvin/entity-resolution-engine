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
      toset(flatten([for c in rule.condition : [for m in c.http_request_method : tolist(m.values)]])) == toset({
        reads            = ["GET", "HEAD"]
        source_reads     = ["GET", "HEAD"]
        public_reference = ["GET", "HEAD"]
        public_legal     = ["GET", "HEAD"]
        public_crawl     = ["GET", "HEAD"]
        public_contact   = ["GET", "POST"]
        logout           = ["POST"]
        pricing          = ["POST"]
        site_analytics   = ["POST"]
        source_writes    = ["POST"]
      }[key])
    ])
    error_message = "Only the declared methods on the website hostname can reach the browser listener."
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
    condition = aws_lb_listener_rule.browser_api["public_reference"].priority == 26 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["public_reference"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/docs/api$", "^/api/openapi$"])
    error_message = "Only the public reference and its OpenAPI document reach this rule."
  }

  assert {
    condition = aws_lb_listener_rule.browser_api["public_contact"].priority == 27 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["public_contact"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/api/contact$"])
    error_message = "Only the public contact path reaches this rule."
  }

  assert {
    condition = aws_lb_listener_rule.browser_api["public_legal"].priority == 29 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["public_legal"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/legal/(privacy|terms|refunds|cookies)$"])
    error_message = "Only the four packaged legal pages reach the static legal page rule."
  }

  assert {
    condition = aws_lb_listener_rule.browser_api["public_crawl"].priority == 30 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["public_crawl"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/(robots[.]txt|sitemap[.]xml)$"])
    error_message = "Only robots.txt and sitemap.xml reach the static crawl metadata rule."
  }

  assert {
    condition = aws_lb_listener_rule.browser_api["site_analytics"].priority == 28 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["site_analytics"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/api/site-analytics$"])
    error_message = "Only the exact public page count POST reaches this rule."
  }

  assert {
    condition = toset(flatten([for c in aws_lb_listener_rule.browser_api["logout"].condition : [
      for p in c.path_pattern : tolist(p.regex_values)
    ]])) == toset(["^/app-api/auth/logout$"])
    error_message = "The website can forward only the dedicated logout POST to this adapter."
  }

  assert {
    condition = alltrue([
      for suffix, matches in {
        ""                                                                = ["source_reads"]
        "/sources"                                                        = ["source_reads"]
        "/sources/activations"                                            = ["source_writes"]
        "/sources/activations/01234567-1234-1234-1234-0123456789ab"       = ["source_reads"]
        "/sources/activations/01234567-1234-1234-1234-0123456789ab/extra" = []
        "/sources/mapping"                                                = ["source_writes"]
        "/sources/drafts"                                                 = ["source_writes"]
        "/sources/analysis"                                               = ["source_writes"]
        "/sources/analysis/extra"                                         = []
        "/s3-ingest"                                                      = ["source_reads"]
        "/imports"                                                        = ["source_writes"]
        "/imports/receipts"                                               = ["source_reads"]
        "/imports/recent"                                                 = []
        "/config"                                                         = []
        "/jobs"                                                           = []
        } : toset(matches) == toset([
          for key in ["source_reads", "source_writes"] : key
          if anytrue(flatten([for c in aws_lb_listener_rule.browser_api[key].condition : [
            for p in c.path_pattern : [
              for pattern in p.regex_values : can(regex(pattern, "/app-api/orgs/acme/datasets/orders${suffix}"))
            ]
          ]]))
      ])
    ])
    error_message = "Each Sources path must reach the Rust browser listener only on its supported methods."
  }

  assert {
    condition = alltrue(flatten([
      for key in ["source_reads", "source_writes"] : [
        for path in [
          "/acme/orders/sources",
          "/acme/orders/sources/new",
          "/api/orgs/acme/datasets/orders/sources",
          "/v1/orgs/acme/datasets/orders/sources",
          "/app-api/orgs/acme/datasets",
          ] : alltrue(flatten([for c in aws_lb_listener_rule.browser_api[key].condition : [
            for p in c.path_pattern : [
              for pattern in p.regex_values : !can(regex(pattern, path))
            ]
        ]]))
      ]
    ]))
    error_message = "Page URLs, customer API paths and the dataset list stay outside the Sources rules."
  }

  assert {
    condition = aws_lb_listener_rule.browser_api["pricing"].priority == 25 && toset(flatten([
      for c in aws_lb_listener_rule.browser_api["pricing"].condition : [
        for p in c.path_pattern : tolist(p.regex_values)
      ]
    ])) == toset(["^/api/pricing/estimate$"])
    error_message = "Only the exact public pricing estimate path is forwarded by this rule."
  }
}
