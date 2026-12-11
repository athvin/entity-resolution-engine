# Operational metrics have closed dimensions in er-obs/src/registry.rs. OTelLib
# is injected by awsemf even with NoDimensionRollup; every query includes it.
locals {
  # `page` is the #1637 rule applied per signal. A Pending runner pod past ten
  # minutes is a customer's run stuck on capacity. A job the dispatcher could
  # claim but has not for fifteen minutes is a customer's run that never
  # starts (#1744): the gauge counts only due jobs held by neither the writer
  # lock nor the org cap, so a purge's grace or a job waiting its turn adds
  # nothing.
  #
  # `minutes` is how many consecutive breaching minutes page. The queue needs
  # three because a job released from a hold shows its whole held time for
  # the one snapshot before the next claim takes it: snapshots are 30s apart,
  # claims at most 5s, so a real stall persists and a release does not.
  age_signals = {
    queue   = { metric = "er.jobs.queue.oldest_age", threshold = 900, minutes = 3, name = "queue-oldest", page = true, title = "Oldest claimable job, since due (seconds)", action = "Inspect dispatcher readiness and claim errors; a job held only by an unreleased remote attempt means reconciliation is stuck." }
    pending = { metric = "er.pods.pending.oldest_age", threshold = 600, minutes = 1, name = "pod-pending", page = true, title = "Oldest Pending runner pod (seconds)", action = "Inspect pod scheduling, image pulls, node capacity and account vCPU quotas." }
  }

  # Where a paging alarm publishes: er-alerts in prod, nowhere in dev. A dev
  # alarm keeps its state and history for the console and health checks, and
  # emails nobody (#1637).
  page_actions = var.page_topic_arn == null ? [] : [var.page_topic_arn]
  age_widgets = [for index, key in ["queue", "pending"] : {
    type = "metric", x = index * 12, y = 46, width = 12, height = 6
    properties = {
      title   = local.age_signals[key].title, region = var.region, view = "timeSeries", period = 60, stat = "Maximum"
      metrics = [[var.metric_namespace, local.age_signals[key].metric, "OTelLib", "er-obs"]]
    }
  }]

  classes = ["S", "M", "L", "other"]
  stages  = ["init", "ingest", "standardize", "match", "reconcile", "assemble", "finish", "apply_staged", "write_back_scan", "reconcile_schema", "profile", "maintain", "extract", "train", "lake_init", "other"]
  panels = [
    { title = "API responses / minute", name = "er.http.requests", dimension = "status_class", values = ["1xx", "2xx", "3xx", "4xx", "5xx", "other"], stat = "Sum" },
    { title = "API response time (mean ms)", name = "er.http.duration", dimension = "status_class", values = ["2xx", "4xx", "5xx"], stat = "Average" },
    { title = "Queued jobs (includes backoff)", name = "er.jobs.queue.depth", dimension = "resource_class", values = local.classes, stat = "Maximum" },
    { title = "Live pod-task claims (includes launch/cancel wait)", name = "er.tasks.active", dimension = "resource_class", values = local.classes, stat = "Maximum" },
    { title = "Enqueue to claim (mean ms)", name = "er.jobs.dispatch.duration", dimension = "resource_class", values = local.classes, stat = "Average" },
  ]
  base_widgets = [for index, panel in local.panels : {
    type = "metric", x = (index % 2) * 12, y = floor(index / 2) * 6 + 4, width = 12, height = 6
    properties = {
      title   = panel.title, region = var.region, view = "timeSeries", period = 60, stat = panel.stat
      metrics = [for value in panel.values : [var.metric_namespace, panel.name, panel.dimension, value, "OTelLib", "er-obs", { label = value }]]
    }
  }]
  stage_widgets = [for index, class in local.classes : {
    type = "metric", x = (index % 2) * 12, y = floor(index / 2) * 6 + 22, width = 12, height = 6
    properties = {
      title   = "Task duration — ${class} (mean ms)", region = var.region, view = "timeSeries", period = 60, stat = "Average"
      metrics = [for stage in local.stages : [var.metric_namespace, "er.tasks.duration", "resource_class", class, "stage", stage, "OTelLib", "er-obs", { label = stage }]]
    }
  }]
  rate_widgets = [for index, signal in ["retry", "no_op"] : {
    type = "metric", x = index * 12, y = 34, width = 12, height = 6
    properties = {
      title = "${signal} task events / second", region = var.region, view = "timeSeries", period = 60, stat = "Sum"
      metrics = concat(
        [for n, class in local.classes : concat(
          [var.metric_namespace, signal == "retry" ? "er.tasks.retries" : "er.tasks.completed", "resource_class", class],
          signal == "no_op" ? ["outcome", "no_op"] : [],
          ["OTelLib", "er-obs", { id = "m${n}", visible = false }]
        )],
        [for n, class in local.classes : [{ expression = "m${n}/PERIOD(m${n})", label = class, id = "r${n}" }]]
      )
    }
  }]
}

resource "aws_cloudwatch_dashboard" "operations" {
  dashboard_name = "er-${var.environment}-operations"
  dashboard_body = jsonencode({ widgets = concat(
    [{ type = "text", x = 0, y = 0, width = 24, height = 4, properties = { markdown = "# ER ${var.environment} operations (shared deployment)\nAPI errors are the 5xx response series. Queue and concurrency are current gauges; the database and managed-pod snapshot heartbeats must be present before an empty age chart means idle. A missing or zero pod heartbeat means Kubernetes observations are unavailable even if database snapshots continue. Counters are interval deltas, so rates divide Sum by the period. Duration charts use means, not percentiles.\n\nPer-tenant data quality remains in the authenticated dataset dashboard (`/{org}/{dataset}/dashboard`) and dataset `/metrics` API, backed by durable lake data. Tenant and dataset identifiers never become CloudWatch dimensions. Task counters are operational observations, not an accounting ledger." } }],
    local.base_widgets,
    [{ type = "metric", x = 12, y = 16, width = 12, height = 6, properties = {
      title   = "Successful queue snapshots / minute (expected about 2)", region = var.region, view = "timeSeries", period = 60, stat = "Sum"
      metrics = [[var.metric_namespace, "er.ops.snapshots", "OTelLib", "er-obs"]]
    } }],
    local.stage_widgets,
    local.rate_widgets,
    [{ type = "metric", x = 0, y = 40, width = 24, height = 6, properties = {
      title = "Confirmed pod OOM kills and evictions / minute", region = var.region, view = "timeSeries", period = 60, stat = "Sum"
      metrics = flatten([for class in local.classes : [for reason in ["oom", "evicted"] : {
        row = [var.metric_namespace, "er.pods.failures", "resource_class", class, "reason", reason, "OTelLib", "er-obs", { label = "${class} ${reason}" }]
      }]])[*].row
    } }],
    local.age_widgets,
    [{ type = "metric", x = 0, y = 52, width = 24, height = 6, properties = {
      title   = "Successful managed-pod snapshots / minute (expected about 2)", region = var.region, view = "timeSeries", period = 60, stat = "Sum"
      metrics = [[var.metric_namespace, "er.pods.snapshots", "OTelLib", "er-obs"]]
    } }],
    [{ type = "metric", x = 0, y = 58, width = 24, height = 6, properties = {
      title   = "EC2 Spot interruption warnings / hour (account-wide; was alarmed above 5 until #1637)", region = var.region, view = "timeSeries", period = 3600, stat = "Sum"
      metrics = [["AWS/Events", "MatchedEvents", "RuleName", aws_cloudwatch_event_rule.spot_interruption.name]]
    } }]
  ) })
}

# Removed by #1637, both dashboard-only now: the queue backlog (100 jobs for
# fifteen minutes, which this system has never approached; the depth chart
# shows it) and the runner OOM and eviction alarms (a task that dies of either
# retries, and one that keeps failing reaches attempt_failure_rate, which is
# the signal a customer feels; the failures chart shows each one).

resource "aws_cloudwatch_metric_alarm" "snapshot_missing" {
  alarm_name          = "er-${var.environment}-operational-snapshot-missing"
  alarm_description   = "No successful queue/concurrency snapshots for three minutes. Check dispatcher process, database reads and the metric export pipeline; empty queue charts are not evidence of idle until this recovers."
  namespace           = var.metric_namespace
  metric_name         = "er.ops.snapshots"
  dimensions          = { OTelLib = "er-obs" }
  statistic           = "Sum"
  period              = 60
  comparison_operator = "LessThanThreshold"
  threshold           = 1
  evaluation_periods  = 3
  datapoints_to_alarm = 3
  treat_missing_data  = "breaching"
  alarm_actions       = local.page_actions
  ok_actions          = local.page_actions
}


resource "aws_cloudwatch_metric_alarm" "age" {
  for_each            = local.age_signals
  alarm_name          = "er-${var.environment}-${each.value.name}"
  alarm_description   = "${each.value.title} exceeds ${each.value.threshold} seconds for ${each.value.minutes} consecutive minute(s). ${each.value.action} Require the matching snapshot heartbeat before treating a quiet chart as healthy."
  namespace           = var.metric_namespace
  metric_name         = each.value.metric
  dimensions          = { OTelLib = "er-obs" }
  statistic           = "Maximum"
  period              = 60
  comparison_operator = "GreaterThanThreshold"
  threshold           = each.value.threshold
  evaluation_periods  = each.value.minutes
  datapoints_to_alarm = each.value.minutes
  treat_missing_data  = "notBreaching"
  alarm_actions       = each.value.page ? local.page_actions : []
  ok_actions          = each.value.page ? local.page_actions : []
}

resource "aws_cloudwatch_metric_alarm" "pod_snapshot_missing" {
  alarm_name          = "er-${var.environment}-pod-snapshot-missing"
  alarm_description   = "No successful managed-pod snapshots for three minutes. Inspect Kubernetes API access, dispatcher readiness and metric export; the pending-age gauge is stale until this recovers. Database snapshots are independent."
  namespace           = var.metric_namespace
  metric_name         = "er.pods.snapshots"
  dimensions          = { OTelLib = "er-obs" }
  statistic           = "Sum"
  period              = 60
  comparison_operator = "LessThanThreshold"
  threshold           = 1
  evaluation_periods  = 3
  datapoints_to_alarm = 3
  treat_missing_data  = "breaching"
  alarm_actions       = local.page_actions
  ok_actions          = local.page_actions
}

# --- #877: the standalone signals that need no cost model -----------------

# Attempt failure rate: failed / (failed + done) over an hour, summed across
# classes. Ten is the alarm's metric-query ceiling, which is why no_op and
# skipped (neither ran a failing body) are left out of the denominator. The
# minimum-volume guard stops a single failed attempt in a quiet hour paging.
resource "aws_cloudwatch_metric_alarm" "attempt_failure_rate" {
  alarm_name          = "er-${var.environment}-attempt-failure-rate"
  alarm_description   = "More than ${var.failure_rate_threshold * 100}% of finished task attempts failed in the last hour (with at least ${var.failure_rate_min_attempts} attempts). Read the failing tasks' error_class: a config or precondition burst is a tenant's input, an internal or infrastructure burst is ours."
  comparison_operator = "GreaterThanThreshold"
  threshold           = var.failure_rate_threshold
  evaluation_periods  = 1
  treat_missing_data  = "notBreaching"
  dynamic "metric_query" {
    for_each = merge(
      { for n, class in local.classes : "f${n}" => { class = class, outcome = "failed" } },
      { for n, class in local.classes : "d${n}" => { class = class, outcome = "done" } },
    )
    content {
      id = metric_query.key
      metric {
        namespace   = var.metric_namespace
        metric_name = "er.tasks.completed"
        dimensions  = { resource_class = metric_query.value.class, outcome = metric_query.value.outcome, OTelLib = "er-obs" }
        period      = 3600
        stat        = "Sum"
      }
    }
  }
  metric_query {
    id          = "rate"
    expression  = "IF((FILL(f0,0)+FILL(f1,0)+FILL(f2,0)+FILL(f3,0)+FILL(d0,0)+FILL(d1,0)+FILL(d2,0)+FILL(d3,0)) >= ${var.failure_rate_min_attempts}, (FILL(f0,0)+FILL(f1,0)+FILL(f2,0)+FILL(f3,0)) / (FILL(f0,0)+FILL(f1,0)+FILL(f2,0)+FILL(f3,0)+FILL(d0,0)+FILL(d1,0)+FILL(d2,0)+FILL(d3,0)), 0)"
    return_data = true
  }
  alarm_actions = local.page_actions
  ok_actions    = local.page_actions
}

# Spot interruptions: the account's EC2 Spot interruption warnings, counted by
# the rule's own MatchedEvents. Every spot instance here is a Karpenter runner
# node, so this is how "spot is cheap enough to tolerate" gets checked rather
# than trusted. The rule needs no target; matching is what is measured.
#
# Charted on the dashboard, not alarmed (#1637). A runner task survives an
# interruption, so a high rate is a NodePool tuning question for whoever reads
# the chart, not something a customer notices. The rule matches account-wide,
# so dev's and prod's charts show the same events.
resource "aws_cloudwatch_event_rule" "spot_interruption" {
  name        = "er-${var.environment}-spot-interruption"
  description = "EC2 Spot interruption warnings, counted for the operations dashboard's spot chart."
  event_pattern = jsonencode({
    source        = ["aws.ec2"]
    "detail-type" = ["EC2 Spot Instance Interruption Warning"]
  })
}
