variable "environment" {
  type = string
}
variable "region" {
  type = string
}
variable "metric_namespace" {
  type = string
}
variable "page_topic_arn" {
  type        = string
  default     = null
  description = "The SNS topic a paging alarm publishes to: er-alerts in prod. Null in dev, where every alarm keeps its state and emails nobody (#1637)."
}
variable "failure_rate_threshold" {
  type        = number
  default     = 0.25
  description = "Page when failed task attempts exceed this share of finished attempts over an hour."
}
variable "failure_rate_min_attempts" {
  type        = number
  default     = 4
  description = "Finished attempts an hour must hold before the failure rate can page, so one failure out of one never does."
}
