# The production twin of envs/dev/alarms-telemetry.tf's span-export-silence
# alarm (#987). The dev file carries the reasoning; it is the same alarm.
#
# #941's wedge: an er-api process that ends spans and exports none for its
# whole lifetime, healing only on restart. It was observed in prod on
# 2026-11-10 by a manual query, because no prod alarm watched it. Without this
# a prod recurrence is invisible, and #987's 'localize a recurrence' can only
# happen by chance.
#
# Prod's collector layers values-prod over the dev values, so the series are
# the same: er.role + OTelLib=er-obs, under ER/Prod. The per-role series is
# only sound while each colour runs one api pod (values-prod inherits
# replicas: 1). A replicas bump disarms it, as the dev file explains.
#
# Silent: no actions (#1637). A wedged exporter loses our traces and nothing a
# customer sees, so it does not email er-alerts. It stays an alarm rather than
# a chart because #987 needs the history of WHEN a wedge happened, and
# /health-sweep reports any alarm sitting in ALARM.

resource "aws_cloudwatch_metric_alarm" "span_export_silence" {
  for_each = toset(["api", "dispatcher"])

  alarm_name = "er-prod-span-export-silence-${each.key}"

  comparison_operator = "GreaterThanThreshold"
  threshold           = 0
  evaluation_periods  = 3
  datapoints_to_alarm = 3

  # A quiet process is not a wedged one: no spans ending means nothing to
  # export, and missing data here is the norm outside working hours.
  treat_missing_data = "notBreaching"

  metric_query {
    id = "ended"
    metric {
      namespace   = "ER/Prod"
      metric_name = "er.telemetry.spans_ended"
      dimensions  = { "er.role" = each.key, OTelLib = "er-obs" }
      period      = 300
      stat        = "Sum"
    }
  }

  metric_query {
    id = "exported"
    metric {
      namespace   = "ER/Prod"
      metric_name = "er.telemetry.spans_exported"
      dimensions  = { "er.role" = each.key, OTelLib = "er-obs" }
      period      = 300
      stat        = "Sum"
    }
  }

  metric_query {
    id          = "silence"
    expression  = "IF(ended>0 AND FILL(exported,0)==0, 1, 0)"
    label       = "spans ending but none exported"
    return_data = true
  }

  alarm_description = "er-${each.key} spans have been ending for 15 minutes with none exported — the #941 signature (a pod whose telemetry looks installed and exports nothing, self-healing only on restart). Check the er.telemetry.span_exports_failed counter and the pod log for 'OTLP span export batch failed'; if neither is present the wedge is in-process, between the batch processor and the wire. The divergence between the two input counters is the localization: ended>0/exported==0 = in-process, exports_failed rising = the collector or the network."
}
