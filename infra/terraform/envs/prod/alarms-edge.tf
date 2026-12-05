# The alarms that would have caught #1567: dupezero.com answered 503 for about
# twenty hours (2026-12-04 08:47Z onward) and nothing said so.
#
# What happened, because each alarm below is shaped by one part of it. Both
# Aurora clusters were stopped by hand. er-server then exited at boot on a
# Postgres connect timeout, so the web-api pod crash-looped, `er-prod-web` lost
# its only registered target, and the ALB answered every request with its own
# 503. Eighteen prod alarms existed, and none of them watched the edge.
#
# The trap that shapes the first alarm: `HealthyHostCount` does not drop to 0
# when the last target goes. It stops being published. The metric read 1 every
# hour up to the 08:20Z hour and then had no datapoints at all. So an alarm
# with the default `treat_missing_data = "missing"` would have sat in
# INSUFFICIENT_DATA for the whole outage and said nothing. Here, missing data
# means breaching, because for this target group "no data" and "no healthy
# targets" are the same fact.
#
# Delivery is a separate problem these alarms cannot fix: they publish to
# er-alerts like every other prod alarm, and whether that topic has a confirmed
# subscriber is a live check (#1107), not something a declaration can show.

locals {
  edge_alarm_topic_arn = "arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"
}

# --- the site: no healthy target behind the edge -----------------------------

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

  # See the header: the metric disappears when the targets do.
  treat_missing_data = "breaching"

  alarm_description = "dupezero.com has no healthy target behind er-prod-edge, so the ALB is answering 503 itself (#1567). Check the web-api pod in namespace `app` (`kubectl --context er-prod -n app get pods`). A CrashLoopBackOff whose er-server log ends in a Postgres connect timeout means the database is unreachable: check `aws rds describe-db-clusters --db-cluster-identifier er-prod` for `stopped`. No pod at all means a deploy or scheduling problem; an empty target group with a healthy pod means the TargetGroupBinding."

  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}

# --- the edge: 5xx the load balancer generated itself ------------------------
#
# ELB 5xx, not target 5xx. These are the responses the ALB produced because it
# could not get one from the app: 502 (bad response), 503 (no targets) and 504
# (timeout). A target 5xx is the application answering with an error, which is
# an application signal and far noisier. The ELB count stays at zero while the
# app is reachable, so a small threshold is not a hair trigger.
#
# This overlaps the alarm above on the "no targets" case on purpose. It also
# covers what that one cannot: a target that passes `/api/healthz` but times
# out or resets on real requests.

resource "aws_cloudwatch_metric_alarm" "edge_elb_5xx" {
  alarm_name = "er-prod-edge-elb-5xx"

  namespace   = "AWS/ApplicationELB"
  metric_name = "HTTPCode_ELB_5XX_Count"
  dimensions = {
    LoadBalancer = aws_lb.edge.arn_suffix
  }
  statistic = "Sum"
  period    = 300

  comparison_operator = "GreaterThanThreshold"
  threshold           = 10
  evaluation_periods  = 2
  datapoints_to_alarm = 2

  # The opposite of the alarm above: this count is only published when there is
  # something to count, so no data means no 5xx.
  treat_missing_data = "notBreaching"

  alarm_description = "er-prod-edge generated more than 10 of its own 5xx responses in each of two 5-minute periods: 502 (bad response from the pod), 503 (no healthy target) or 504 (the pod timed out) (#1567). If er-prod-web-no-healthy-targets is also firing, start there. Otherwise check the web-api pod's restarts and its er-web/er-server logs for slow or reset requests."

  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}

# --- SES reputation ------------------------------------------------------------
#
# Account-level, not per configuration set: these are the two numbers AWS
# itself reviews, and crossing its thresholds puts sending under review or
# pauses it for the whole account, so dev's sandbox sends count too. The
# production-access request filed on 2026-12-05 states we alarm on both.
#
# Thresholds are AWS's own WARNING levels, one step below review: 5% bounces
# (review at 10%) and 0.1% complaints (review at 0.5%). Alarming at the review
# level would mean finding out when it is already AWS's decision.
#
# Both rates are published only while mail is being sent, so no data is normal
# (and today, with prod mail off, it is the only state).

resource "aws_cloudwatch_metric_alarm" "ses_reputation" {
  for_each = {
    bounce = {
      metric    = "Reputation.BounceRate"
      threshold = 0.05
      what      = "bounce rate reached 5%, AWS's warning level; at 10% AWS places the account under review"
    }
    complaint = {
      metric    = "Reputation.ComplaintRate"
      threshold = 0.001
      what      = "complaint rate reached 0.1%, AWS's warning level; at 0.5% AWS places the account under review"
    }
  }

  alarm_name = "er-prod-ses-${each.key}-rate"

  namespace   = "AWS/SES"
  metric_name = each.value.metric
  statistic   = "Maximum"
  period      = 3600

  comparison_operator = "GreaterThanOrEqualToThreshold"
  threshold           = each.value.threshold
  evaluation_periods  = 1
  datapoints_to_alarm = 1

  treat_missing_data = "notBreaching"

  alarm_description = "SES (account-wide, us-east-2) ${each.value.what} (#1567). The suppression list already stops repeat sends to an address that bounced or complained, so a rising rate means new bad addresses: check which template is sending (the er-prod configuration set's events on the er-prod-ses-delivery topic) before sending more."

  alarm_actions = [local.edge_alarm_topic_arn]
  ok_actions    = [local.edge_alarm_topic_arn]
}
