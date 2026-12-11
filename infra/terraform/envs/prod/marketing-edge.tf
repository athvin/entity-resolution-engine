variable "rust_marketing_pages" {
  description = "Serve the canonical public marketing pages through the Rust browser target. Immutable bundles stay available on either setting."
  type        = bool
  default     = true
}

locals {
  public_marketing_routes = {
    overview = {
      priority = 60
      paths = [
        "^/(about|contact|docs|faq|how-it-works|integrations|pricing|product|security)?$",
        "^/features/(data-prep|golden-records|matching|review)$",
      ]
    }
    solutions = {
      priority = 61
      paths = [
        "^/solutions$",
        "^/solutions/roles/(it-and-security|marketing|revenue-operations|salesforce-admins)$",
      ]
    }
    industries = {
      priority = 62
      paths = [
        "^/solutions/industries/(education|financial-services|healthcare-and-life-sciences|manufacturing)$",
        "^/solutions/industries/(nonprofit|real-estate|technology)$",
      ]
    }
    resources = {
      priority = 63
      paths = [
        "^/(blog|resources)$",
        "^/resources/(causes-of-salesforce-duplicates|matching-rules-explained|preparing-for-a-bulk-merge)$",
      ]
    }
    articles = {
      priority = 64
      paths = [
        "^/blog/(estimating-what-duplicates-cost|every-match-should-come-with-its-reasons|leads-contacts-and-the-person-in-between)$",
      ]
    }
    public_files = {
      priority = 65
      paths = [
        "^/(favicon[.]ico|icon[.]svg|opengraph-image[.]png)$",
        "^/(brand|samples|screenshots)/[^/]+$",
      ]
    }
  }
}

resource "aws_lb_listener_rule" "browser_marketing" {
  for_each = var.rust_marketing_pages ? local.public_marketing_routes : {}

  # A page may reference a chunk as soon as it goes live. Keep this rule
  # dependency in Terraform so the archive is reachable before any page moves.
  depends_on = [aws_lb_listener_rule.browser_assets]

  listener_arn = aws_lb_listener.https.arn
  priority     = each.value.priority

  action {
    type             = "forward"
    target_group_arn = aws_lb_target_group.browser.arn
  }

  condition {
    host_header {
      values = [var.edge_domain]
    }
  }

  condition {
    http_request_method {
      values = ["GET", "HEAD"]
    }
  }

  condition {
    path_pattern {
      regex_values = each.value.paths
    }
  }
}
