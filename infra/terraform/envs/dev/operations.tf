# The dev collector exports these instruments to ER/Dev.
#
# No page topic (#1637). Dev alarms keep their state and history, which the
# console and /health-sweep read, and email nobody: a dev pod OOM or a dev
# queue backlog must never land in the inbox that hears prod is down.
module "operations" {
  source           = "../../modules/operational-observability"
  environment      = "dev"
  region           = "us-east-2"
  metric_namespace = "ER/Dev"
  page_topic_arn   = null
}
