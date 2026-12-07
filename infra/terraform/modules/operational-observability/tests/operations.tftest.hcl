mock_provider "aws" {}

variables {
  environment      = "test"
  region           = "us-east-2"
  metric_namespace = "ER/Test"
  page_topic_arn   = "arn:aws:sns:us-east-2:123456789012:alerts"
}

run "operational_signal_contract" {
  command = plan

  assert {
    condition = (
      aws_cloudwatch_metric_alarm.snapshot_missing.treat_missing_data == "breaching" &&
      aws_cloudwatch_metric_alarm.snapshot_missing.metric_name == "er.ops.snapshots" &&
      aws_cloudwatch_metric_alarm.snapshot_missing.dimensions["OTelLib"] == "er-obs" &&
      length(aws_cloudwatch_metric_alarm.snapshot_missing.dimensions) == 1 &&
      aws_cloudwatch_metric_alarm.snapshot_missing.alarm_actions == toset([var.page_topic_arn]) &&
      aws_cloudwatch_metric_alarm.snapshot_missing.ok_actions == toset([var.page_topic_arn])
    )
    error_message = "An absent snapshot must page; otherwise an idle queue and a dead producer look identical. It caught #1567 ten minutes after the database stopped."
  }
  assert {
    condition = (
      aws_cloudwatch_metric_alarm.age["queue"].threshold == 900 &&
      aws_cloudwatch_metric_alarm.age["queue"].metric_name == "er.jobs.queue.oldest_age" &&
      aws_cloudwatch_metric_alarm.age["pending"].threshold == 600 &&
      aws_cloudwatch_metric_alarm.age["pending"].metric_name == "er.pods.pending.oldest_age" &&
      alltrue([for alarm in aws_cloudwatch_metric_alarm.age :
        alarm.comparison_operator == "GreaterThanThreshold" && alarm.statistic == "Maximum" &&
        alarm.period == 60 && alarm.evaluation_periods == alarm.datapoints_to_alarm &&
        alarm.treat_missing_data == "notBreaching" &&
        alarm.dimensions == tomap({ OTelLib = "er-obs" }) &&
        alarm.alarm_actions == toset([var.page_topic_arn]) &&
        alarm.ok_actions == toset([var.page_topic_arn])
      ]) &&
      aws_cloudwatch_metric_alarm.age["pending"].evaluation_periods == 1 &&
      aws_cloudwatch_metric_alarm.age["queue"].evaluation_periods == 3
    )
    error_message = "Age alerts must compare current second-valued maxima against the required bounds, and both page. The queue needs three consecutive minutes, so a job released from a writer-lock or org-cap hold, which shows its held time for one snapshot before it is claimed, never pages (#1744)."
  }
  assert {
    condition = (
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.metric_name == "er.pods.snapshots" &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.dimensions == tomap({ OTelLib = "er-obs" }) &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.threshold == 1 &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.statistic == "Sum" &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.period == 60 &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.evaluation_periods == 3 &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.datapoints_to_alarm == 3 &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.treat_missing_data == "breaching" &&
      aws_cloudwatch_metric_alarm.pod_snapshot_missing.alarm_actions == toset([var.page_topic_arn])
    )
    error_message = "A failed pod observation must page independently of healthy database snapshots."
  }
  assert {
    condition = alltrue(flatten([
      for widget in jsondecode(aws_cloudwatch_dashboard.operations.dashboard_body).widgets : [
        for row in try(widget.properties.metrics, []) :
        can(row[0].expression) ? true : row[0] == "AWS/Events" ? row[1] == "MatchedEvents" : (
          contains(row, "OTelLib") && contains(row, "er-obs") &&
          contains(["er.http.requests", "er.http.duration", "er.jobs.queue.depth", "er.tasks.active", "er.jobs.dispatch.duration", "er.ops.snapshots", "er.tasks.duration", "er.tasks.retries", "er.tasks.completed", "er.pods.failures", "er.jobs.queue.oldest_age", "er.pods.pending.oldest_age", "er.pods.snapshots"], row[1])
        )
      ]
    ]))
    error_message = "Every er-obs widget must query a declared instrument with awsemf's actual OTelLib dimension; the one other row is the spot rule's own match count."
  }
}

run "standalone_alarms_877" {
  command = plan

  assert {
    condition = (
      length(aws_cloudwatch_metric_alarm.attempt_failure_rate.metric_query) == 9 &&
      aws_cloudwatch_metric_alarm.attempt_failure_rate.threshold == 0.25 &&
      aws_cloudwatch_metric_alarm.attempt_failure_rate.treat_missing_data == "notBreaching" &&
      aws_cloudwatch_metric_alarm.attempt_failure_rate.alarm_actions == toset([var.page_topic_arn]) &&
      alltrue([for q in aws_cloudwatch_metric_alarm.attempt_failure_rate.metric_query :
        q.metric[0].period == 3600 if length(q.metric) > 0
      ])
    )
    error_message = "The failure-rate alarm must read failed and done for every class over an hour, within the ten-query ceiling, behind a volume guard."
  }
  assert {
    condition = (
      jsondecode(aws_cloudwatch_event_rule.spot_interruption.event_pattern)["detail-type"] == ["EC2 Spot Instance Interruption Warning"] &&
      anytrue([for widget in jsondecode(aws_cloudwatch_dashboard.operations.dashboard_body).widgets :
        try(widget.properties.metrics[0] == ["AWS/Events", "MatchedEvents", "RuleName", "er-test-spot-interruption"], false)
      ])
    )
    error_message = "Spot interruptions are counted from the interruption-warning rule's own matches and charted, not alarmed (#1637)."
  }
}

# Dev passes no topic. Every alarm keeps its state and history and emails
# nobody, so a dev pod OOM can never land in the inbox prod being down does.
run "dev_pages_nobody" {
  command = plan

  variables {
    environment    = "dev"
    page_topic_arn = null
  }

  assert {
    condition = alltrue([
      for alarm in concat(
        [aws_cloudwatch_metric_alarm.snapshot_missing, aws_cloudwatch_metric_alarm.pod_snapshot_missing, aws_cloudwatch_metric_alarm.attempt_failure_rate],
        values(aws_cloudwatch_metric_alarm.age),
      ) : length(alarm.alarm_actions) == 0 && length(alarm.ok_actions) == 0
    ])
    error_message = "With no page topic, no alarm may carry an action (#1637)."
  }
}
