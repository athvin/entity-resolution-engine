# Workspace handles incoming mail on the apex. Terraform's existing SES
# mail.dupezero.com records are the separate outbound envelope sender.
resource "cloudflare_dns_record" "dmarc" {
  zone_id = var.cloudflare_zone_id
  name    = "_dmarc.${var.edge_domain}"
  type    = "TXT"
  content = "v=DMARC1; p=none"
  ttl     = 600
}

resource "aws_sns_topic" "ses_delivery" {
  name = "er-prod-ses-delivery"
}

data "aws_iam_policy_document" "ses_delivery" {
  statement {
    actions   = ["sns:Publish"]
    resources = [aws_sns_topic.ses_delivery.arn]

    principals {
      type        = "Service"
      identifiers = ["ses.amazonaws.com"]
    }

    condition {
      test     = "StringEquals"
      variable = "AWS:SourceAccount"
      values   = [data.aws_caller_identity.current.account_id]
    }
    condition {
      test     = "ArnEquals"
      variable = "AWS:SourceArn"
      values   = ["arn:aws:ses:us-east-2:${data.aws_caller_identity.current.account_id}:configuration-set/${module.ses.configuration_set_name}"]
    }
  }
}

resource "aws_sns_topic_policy" "ses_delivery" {
  arn    = aws_sns_topic.ses_delivery.arn
  policy = data.aws_iam_policy_document.ses_delivery.json
}

resource "aws_sesv2_configuration_set_event_destination" "delivery" {
  configuration_set_name = module.ses.configuration_set_name
  event_destination_name = "delivery-status"

  event_destination {
    enabled              = true
    matching_event_types = ["DELIVERY", "BOUNCE", "REJECT", "DELIVERY_DELAY"]

    sns_destination {
      topic_arn = aws_sns_topic.ses_delivery.arn
    }
  }

  depends_on = [aws_sns_topic_policy.ses_delivery]
}

resource "aws_sqs_queue" "contact_delivery" {
  name                       = "er-prod-contact-delivery"
  sqs_managed_sse_enabled    = true
  visibility_timeout_seconds = 60
  message_retention_seconds  = 345600
}

data "aws_iam_policy_document" "contact_delivery_queue" {
  statement {
    actions   = ["sqs:SendMessage"]
    resources = [aws_sqs_queue.contact_delivery.arn]

    principals {
      type        = "Service"
      identifiers = ["sns.amazonaws.com"]
    }

    condition {
      test     = "ArnEquals"
      variable = "aws:SourceArn"
      values   = [aws_sns_topic.ses_delivery.arn]
    }
  }
}

resource "aws_sqs_queue_policy" "contact_delivery" {
  queue_url = aws_sqs_queue.contact_delivery.url
  policy    = data.aws_iam_policy_document.contact_delivery_queue.json
}

resource "aws_sns_topic_subscription" "contact_delivery" {
  topic_arn            = aws_sns_topic.ses_delivery.arn
  protocol             = "sqs"
  endpoint             = aws_sqs_queue.contact_delivery.arn
  raw_message_delivery = true
  filter_policy_scope  = "MessageBody"
  filter_policy = jsonencode({
    mail = {
      tags = {
        contact_submission = [{ exists = true }]
      }
    }
  })
  depends_on = [aws_sqs_queue_policy.contact_delivery]
}

data "aws_iam_policy_document" "consume_contact_delivery" {
  statement {
    actions   = ["sqs:ReceiveMessage", "sqs:DeleteMessage"]
    resources = [aws_sqs_queue.contact_delivery.arn]
  }
}

resource "aws_iam_role_policy" "consume_contact_delivery" {
  name   = "consume-contact-delivery-events"
  role   = aws_iam_role.er_api_pod.id
  policy = data.aws_iam_policy_document.consume_contact_delivery.json
}

resource "aws_cloudwatch_metric_alarm" "contact_delivery_behind" {
  alarm_name          = "er-prod-contact-delivery-events-behind"
  alarm_description   = "The website contact delivery worker is behind on SES events."
  namespace           = "AWS/SQS"
  metric_name         = "ApproximateAgeOfOldestMessage"
  dimensions          = { QueueName = aws_sqs_queue.contact_delivery.name }
  statistic           = "Maximum"
  period              = 60
  evaluation_periods  = 2
  comparison_operator = "GreaterThanThreshold"
  threshold           = 300
  treat_missing_data  = "notBreaching"
  alarm_actions       = ["arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"]
  ok_actions          = ["arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"]
}

output "contact_delivery_queue_url" {
  description = "Set as erserver.email.contactQueueUrl after the queue has applied."
  value       = aws_sqs_queue.contact_delivery.url
}

resource "aws_cloudwatch_metric_alarm" "contact_attention" {
  alarm_name          = "er-prod-contact-needs-attention"
  alarm_description   = "Website contact delivery needs operator attention. Find receipt IDs in production er-server logs."
  namespace           = "ER/Prod"
  metric_name         = "er.contact.attention"
  dimensions          = { OTelLib = "er-obs" }
  statistic           = "Maximum"
  period              = 60
  evaluation_periods  = 2
  comparison_operator = "GreaterThanThreshold"
  threshold           = 0
  treat_missing_data  = "notBreaching"
  alarm_actions       = ["arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"]
  ok_actions          = ["arn:aws:sns:us-east-2:${data.aws_caller_identity.current.account_id}:er-alerts"]
}
