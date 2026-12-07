# The production collector installed by #944 emits these bounded metrics.
# Missing snapshots alert rather than making an empty dashboard look healthy.
#
# Prod's paging alarms publish to er-alerts. Which of the module's alarms page
# is decided inside it (#1637): both snapshot heartbeats, a claimable job
# unclaimed for fifteen minutes (#1744), a stuck Pending pod and the attempt
# failure rate.
module "operations" {
  source           = "../../modules/operational-observability"
  environment      = "prod"
  region           = "us-east-2"
  metric_namespace = "ER/Prod"
  page_topic_arn   = "arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"
}
