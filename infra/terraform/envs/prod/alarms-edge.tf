# The alarms that would have caught #1567: dupezero.com answered 503 for about
# twenty hours (2026-12-04 08:47Z onward) and nothing said so.
#
# Two alarms, deliberately. The rule is to alarm only on what a customer would
# notice and someone has to act on; everything else belongs on a dashboard.
# #1637 applied the same rule to every other alarm in the account. A
# load-balancer 5xx alarm and separate bounce and complaint alarms were drafted
# and dropped: the 5xx case overlaps the first alarm almost entirely, and one
# reputation alarm is enough to say "look at SES".
#
# Delivery is a separate problem these alarms cannot fix: they publish to
# er-alerts like every other paging prod alarm, and whether that topic has a confirmed
# subscriber is a live check (#1107), not something a declaration can show.

# Constructed rather than read with `data "aws_sns_topic"`: a data source can
# only read the past, and core's plan runs beside this one, not before it.
locals {
  edge_alarm_topic_arn = "arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"
}

# --- the site is down: no healthy target behind the edge ----------------------
#
# What happened, because the alarm is shaped by it. Both Aurora clusters were
# stopped by hand. er-server then exited at boot on a Postgres connect timeout,
# so the web-api pod crash-looped, `er-prod-web` lost its only registered
# target, and the ALB answered every request with its own 503. Any cause of an
# outage ends in this same place, which is why one alarm here covers them.
#
# The trap: `HealthyHostCount` does not drop to 0 when the last target goes. It
# stops being published. The metric read 1 every hour up to the 08:20Z hour and
# then had no datapoints at all. An alarm with the default
# `treat_missing_data = "missing"` would have sat in INSUFFICIENT_DATA for the
# whole outage and said nothing. Here, missing data means breaching, because
# for this target group "no data" and "no healthy targets" are the same fact.

resource "aws_cloudwatch_metric_alarm" "web_no_healthy_targets" {
  alarm_name = "er-prod-web-no-healthy-targets"

  namespace   = "AWS/ApplicationELB"
  metric_name = "HealthyHostCount"
  dimensions = {
    LoadBalancer = aws_lb.edge.arn_suffix
    TargetGroup  = aws_lb_target_group.web.arn_suffix
  }
  statistic = "Minimum"
  period    = 60

  comparison_operator = "LessThanThreshold"
  threshold           = 1

  # Three of five minutes, not one. The web pod is `Recreate`-strategy behind
  # a blue/green cutover, so a deploy can briefly leave the group empty while
  # the new colour's pod passes its health check (2 × 15s). That is a deploy,
  # not an outage, and should not page anyone; three minutes with no healthy
  # target is an outage whatever caused it.
  evaluation_periods  = 5
  datapoints_to_alarm = 3

  # See above: the metric disappears when the targets do.
  treat_missing_data = "breaching"

  alarm_description = "dupezero.com is down: no healthy target behind er-prod-edge, so the ALB is answering 503 itself (#1567). Check the web-api pod in namespace `app` (`kubectl --context er-prod -n app get pods`). A CrashLoopBackOff whose er-server log ends in a Postgres connect timeout means the database is unreachable: check `aws rds describe-db-clusters --db-cluster-identifier er-prod` for `stopped`. No pod at all means a deploy or scheduling problem; an empty target group with a healthy pod means the TargetGroupBinding."

  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}

# Page once the Rust group serves customer traffic. During staging its
# absence is expected and the web target group continues to serve the API.
resource "aws_cloudwatch_metric_alarm" "customer_api_no_healthy_targets" {
  count               = var.customer_api_traffic_percent > 0 ? 1 : 0
  alarm_name          = "er-prod-customer-api-no-healthy-targets"
  alarm_description   = "The public Rust API has no healthy target. Check the er-customer-api TargetGroupBinding and port 8001 readiness before moving traffic."
  namespace           = "AWS/ApplicationELB"
  metric_name         = "HealthyHostCount"
  statistic           = "Minimum"
  period              = 60
  comparison_operator = "LessThanThreshold"
  threshold           = 1
  evaluation_periods  = 5
  datapoints_to_alarm = 3
  treat_missing_data  = "breaching"
  dimensions = {
    LoadBalancer = aws_lb.edge.arn_suffix
    TargetGroup  = aws_lb_target_group.customer_api.arn_suffix
  }
  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}

# A deploy canary failed or could not prove the flip. The deploy publishes 0
# for a pass and 1 for every other verdict, so the next healthy rollout clears
# this alarm. Missing data is normal between deploys.
resource "aws_cloudwatch_metric_alarm" "deploy_canary_failures" {
  alarm_name          = "er-prod-deploy-canary-failures"
  alarm_description   = "The production blue/green canary failed or was inconclusive. Read the deploy run's probe verdict and flip back with scripts/ci/deploy-cutover.sh if customer traffic is affected."
  namespace           = "ER/Deploy"
  metric_name         = "CanaryFailures"
  statistic           = "Maximum"
  period              = 60
  comparison_operator = "GreaterThanOrEqualToThreshold"
  threshold           = 1
  evaluation_periods  = 1
  datapoints_to_alarm = 1
  treat_missing_data  = "notBreaching"
  alarm_actions       = [local.edge_alarm_topic_arn]
  ok_actions          = [local.edge_alarm_topic_arn]
}

# --- SES reputation at risk ---------------------------------------------------
#
# One alarm over AWS's two reputation numbers: it fires when EITHER reaches
# AWS's own warning level, one step below review. That is 5% bounces (review
# at 10%) and 0.1% complaints (review at 0.5%). Alarming at the review level
# would mean finding out when it is already AWS's decision. The
# production-access request filed on 2026-12-05 states we alarm on both.
#
# Account-level, not per configuration set: these are the numbers AWS itself
# reviews, and crossing its thresholds affects sending for the whole account,
# so dev's sandbox sends count too.
#
# Both rates are published only while mail is being sent, so no data is normal
# (and today, with prod mail off, it is the only state). FILL keeps one silent
# input from blanking the expression while the other has data.

resource "aws_cloudwatch_metric_alarm" "ses_reputation" {
  alarm_name = "er-prod-ses-reputation"

  comparison_operator = "GreaterThanOrEqualToThreshold"
  threshold           = 1
  evaluation_periods  = 1
  datapoints_to_alarm = 1

  treat_missing_data = "notBreaching"

  metric_query {
    id = "bounce"
    metric {
      namespace   = "AWS/SES"
      metric_name = "Reputation.BounceRate"
      period      = 3600
      stat        = "Maximum"
    }
  }

  metric_query {
    id = "complaint"
    metric {
      namespace   = "AWS/SES"
      metric_name = "Reputation.ComplaintRate"
      period      = 3600
      stat        = "Maximum"
    }
  }

  metric_query {
    id          = "at_risk"
    expression  = "IF(FILL(bounce, 0) >= 0.05 OR FILL(complaint, 0) >= 0.001, 1, 0)"
    label       = "bounce rate >= 5% or complaint rate >= 0.1%"
    return_data = true
  }

  alarm_description = "SES reputation is at AWS's warning level (account-wide, us-east-2): the bounce rate reached 5% (review at 10%) or the complaint rate reached 0.1% (review at 0.5%) (#1567). The suppression list already stops repeat sends to an address that bounced or complained, so a rising rate means new bad addresses. Check which rate it is (`Reputation.BounceRate` / `Reputation.ComplaintRate` in AWS/SES) and which template is sending (the er-prod configuration set's events on the er-prod-ses-delivery topic) before sending more."

  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}
