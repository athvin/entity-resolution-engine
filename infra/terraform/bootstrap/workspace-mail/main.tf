terraform {
  required_version = ">= 1.11"

  required_providers {
    external = {
      source  = "hashicorp/external"
      version = "~> 2.3"
    }
    googleworkspace = {
      source  = "registry.opentofu.org/spokane-mountaineers/googleworkspace"
      version = "= 0.1.10"
    }
  }
}

# The Directory provider and mailbox lookup use the same short-lived
# GOOGLEWORKSPACE_ACCESS_TOKEN from the operator environment.
provider "googleworkspace" {}

locals {
  aliases = {
    "sales@dupezero.com"         = "info@dupezero.com"
    "notifications@dupezero.com" = "support@dupezero.com"
  }
}

data "external" "mailbox" {
  for_each = local.aliases
  program  = ["python3", "${path.module}/../../../../scripts/workspace-mailbox.py"]

  query = {
    primary = each.value
    alias   = each.key
  }
}

resource "googleworkspace_user_alias" "mail" {
  for_each = local.aliases
  alias    = each.key
  user_id  = data.external.mailbox[each.key].result.id

  lifecycle {
    prevent_destroy = true
  }
}

# Adopt aliases already delivered to their intended inbox. Directory rejects
# an insert if another user or group owns the address.
import {
  for_each = { for alias, box in data.external.mailbox : alias => box.result.id if box.result.alias_present == "true" }
  to       = googleworkspace_user_alias.mail[each.key]
  id       = "${each.value}/${each.key}"
}
