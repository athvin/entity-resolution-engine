# The cost roll-up's five scalars, charted (#1637).
#
# `er-server cost-roll` runs daily in each environment (envs/dev/cost-roll.tf,
# envs/prod/cost-roll.tf) and publishes five aggregate numbers to ER/Cost,
# keyed by Environment. Until #1637 each was an alarm on the shared er-alerts
# inbox, ten in all. They are monthly business signals rather than incidents:
# a customer notices none of them, and the right response to each is a look at
# the roll-up's report, not an action within the hour. One of them could not
# work at all yet: with a single tenant, MaxTenantSpendShare is 1.0 by
# construction, so both copies sat in ALARM from their first roll.
#
# So they live here: one account-level dashboard, because the CUR, the Athena
# workgroup and the roll's inputs are account-wide (cur.tf, athena.tf), with
# dev and prod drawn side by side. Each chart keeps the threshold its alarm
# used, as a line, so "is this bad?" still has the same answer.
#
# Cost: CloudWatch includes three dashboards at no charge, and this is the
# third (the other two are er-dev-operations and er-prod-operations).

locals {
  cost_dashboard_series = [
    { metric = "MaxTenantSpendShare", title = "Largest org's share of runner spend", threshold = 0.5, line = "0.5: one org is half the spend" },
    { metric = "MaxTenantDisproportion", title = "Worst dataset: share of spend / share of records", threshold = 3, line = "3x: a small dataset costing like a big one" },
    { metric = "FailedRunSpendShare", title = "Share of runner spend on failed or retried attempts", threshold = 0.2, line = "0.2" },
    { metric = "MaxCostPerMillionMoMChange", title = "Worst dataset: cost per million records, month over month", threshold = 0.5, line = "+50%" },
    { metric = "CurStalenessHours", title = "Hours since the CUR's newest line", threshold = 48, line = "48h: attribution falls back to allocated" },
  ]
}

resource "aws_cloudwatch_dashboard" "cost" {
  dashboard_name = "er-cost"
  dashboard_body = jsonencode({
    start = "-P90D"
    widgets = concat(
      [{
        type = "text", x = 0, y = 0, width = 24, height = 5
        properties = {
          markdown = join("\n", [
            "# Cost roll-up (dev and prod)",
            "Published once a day by the `er-cost-roll` CronJob in each environment. These were alarms until #1637; they are business signals, read here and in the roll-up's report, not paged on.",
            "",
            "**Which org or dataset:** the roll-up's report (the CronJob's log) names it; tenants are never a metric dimension. **Spend share** above 0.5 is a pricing or runaway-job signal, and is 1.0 by construction while there is one tenant. **Disproportion** at 3x or more on 2 of 3 days is a small dataset costing like a big one. **Failed-run share** above 0.2: check the failing task class and its error_class. **Cost per million** up 50% on two rolls is a dataset degrading (tune its blocking). **CUR staleness** past 48h: check the export in core/cur.tf.",
          ])
        }
      }],
      [for index, series in local.cost_dashboard_series : {
        type = "metric", x = (index % 2) * 12, y = 5 + floor(index / 2) * 6, width = 12, height = 6
        properties = {
          title   = series.title
          region  = "us-east-2"
          view    = "timeSeries"
          period  = 86400
          stat    = "Maximum"
          metrics = [for env in ["prod", "dev"] : ["ER/Cost", series.metric, "Environment", env, { label = env }]]
          annotations = {
            horizontal = [{ value = series.threshold, label = series.line }]
          }
        }
      }],
    )
  })
}
