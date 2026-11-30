mock_provider "external" {}
mock_provider "googleworkspace" {}

run "add_sales_and_adopt_notifications" {
  command = plan

  override_data {
    target = data.external.mailbox["sales@dupezero.com"]
    values = { result = { id = "101", alias_present = "false" } }
  }
  override_data {
    target = data.external.mailbox["notifications@dupezero.com"]
    values = { result = { id = "202", alias_present = "true" } }
  }

  override_resource {
    target = googleworkspace_user_alias.mail["notifications@dupezero.com"]
    values = { id = "202/notifications@dupezero.com" }
  }

  assert {
    condition = (
      data.external.mailbox["sales@dupezero.com"].query.primary == "info@dupezero.com" &&
      data.external.mailbox["notifications@dupezero.com"].query.primary == "support@dupezero.com" &&
      googleworkspace_user_alias.mail["sales@dupezero.com"].user_id == "101" &&
      googleworkspace_user_alias.mail["notifications@dupezero.com"].user_id == "202"
    )
    error_message = "Sales must route to the info mailbox and notifications to the support mailbox."
  }
}
