# The demo operator created this record outside Terraform. Import the existing
# record before removing it so the guarded DNS apply can show the deletion.
variable "adopt_retired_duckfleet_dns" {
  type    = bool
  default = false
}

data "cloudflare_dns_records" "retired_duckfleet" {
  count   = var.adopt_retired_duckfleet_dns ? 1 : 0
  zone_id = var.cloudflare_zone_id
  name    = { exact = "duckfleet-demo.dupezero.com" }
  type    = "CNAME"

  lifecycle {
    postcondition {
      condition = try(
        trimsuffix(one(self.result).content, ".") == "k8s-duckflee-duckflee-de56397766-177606107.us-east-2.elb.amazonaws.com",
        false
      )
      error_message = "Expected exactly one CNAME to the retired demo ALB."
    }
  }
}

locals {
  retired_duckfleet_dns = { for records in data.cloudflare_dns_records.retired_duckfleet : "demo" => one(records.result) }
}

import {
  for_each = local.retired_duckfleet_dns
  to       = cloudflare_dns_record.retired_duckfleet[each.key]
  id       = "${var.cloudflare_zone_id}/${each.value.id}"
}

resource "cloudflare_dns_record" "retired_duckfleet" {
  for_each = local.retired_duckfleet_dns
  zone_id  = var.cloudflare_zone_id
  name     = each.value.name
  type     = each.value.type
  content  = each.value.content
  ttl      = each.value.ttl
  proxied  = each.value.proxied

  lifecycle {
    ignore_changes = all
  }
}
