# Bedrock model access: the account's acceptance of Anthropic's terms (#1814).
#
# It lives in core because it is account-wide. There is one AWS account, and
# environments are separated only by name prefix (infrastructure.md §3), so an
# agreement accepted here serves er-dev and er-prod alike. AWS states the scope
# itself: model access "applies in all commercial AWS Regions where the model is
# supported", and the first-time-use form is filed "one time per account ...
# across all commercial regions". Declaring either one in a workload env would
# make two stacks own one account-level fact.
#
# The other half, the IAM that lets a pod INVOKE a model, is per environment and
# per identity: envs/dev/bedrock.tf and envs/prod/bedrock.tf. A model needs
# both halves. Without an agreement, `InvokeModel` answers `AccessDenied` /
# `Operation not allowed`, however the IAM reads.
#
# Read the state with the read-only calls this ticket's ledger records:
#   aws bedrock get-use-case-for-model-access
#   aws bedrock get-foundation-model-availability --model-id <id>
# `agreementAvailability.status` AVAILABLE and `authorizationStatus` AUTHORIZED
# is a model the account can call. PENDING means AWS is still setting up the
# agreement; it emails when that finishes.

variable "bedrock_use_case_form" {
  description = <<-EOT
    The Anthropic first-time-use form, the body of `PutUseCaseForModelAccess`.
    The resource below JSON-encodes it with AWS's field names.

    The values were confirmed by the account owner on 2026-12-06. None is
    secret, so they are committed in plain text, which in this public
    repository makes them public too. `intended_users` is AWS's enum: "0" internal,
    "1" external, "2" both. `industry` is a free string (the API documents
    `industryOption` as a string of at most 128 characters, not a list), so
    `other_industry` stays empty.

    AWS requires the form only for Anthropic models EARLIER than Claude
    Opus 4.7. The models agreed below are newer and do not need it. It would
    be filed once, so that an older model an org selects (the org's model is
    free-form) is not refused for want of it. AWS refuses the submission
    today, though, and `bedrock_submit_use_case_form` below holds it back.

    The provider cannot update the form. A changed value fails the apply
    rather than resubmitting, so treat these values as write-once. Setting the
    variable to null stops managing the form, and AWS keeps what was filed.
  EOT
  type = object({
    company_name    = string
    company_website = string
    intended_users  = string
    industry        = string
    other_industry  = optional(string, "")
    use_cases       = string
  })
  default = {
    company_name    = "DupeZero"
    company_website = "https://dupezero.com"
    intended_users  = "1"
    industry        = "Technology / Software (SaaS)"
    use_cases       = "Entity resolution and data deduplication SaaS. Claude reviews candidate duplicate record pairs within customer-set policies, suggests cleanup and survivorship rules, and analyses source fields. A person can undo any AI decision."
  }

  # The API's own limits, checked at plan rather than discovered by a
  # failed apply on main.
  validation {
    condition = alltrue([
      for f in(var.bedrock_use_case_form == null ? [] : [var.bedrock_use_case_form]) :
      contains(["0", "1", "2"], f.intended_users)
      && length(f.company_name) <= 128 && length(f.company_website) <= 128
      && length(f.industry) <= 128 && length(f.other_industry) <= 128
      && length(f.use_cases) <= 8192
    ])
    error_message = "intended_users must be \"0\", \"1\" or \"2\"; the name, website and industry fields are at most 128 characters, use_cases at most 8192."
  }
}

variable "bedrock_submit_use_case_form" {
  description = <<-EOT
    Whether to submit the form above. Off, because AWS refuses it for this
    account. #1816's first core apply on main (run 47732206039, 2026-12-07)
    got:

      PutUseCaseForModelAccess, ValidationException: Your account is not
      authorized to perform this action. Please create a support case ...
      with details about your use case

    That refusal came from AWS itself. The apply role is AdministratorAccess,
    so no IAM change gets past it. Only the account owner can, through an AWS
    Support case (#1818). It costs the models agreed below nothing, because they
    do not need the form. Set this to true once Support has enabled the call.
  EOT
  type        = bool
  default     = false
}

variable "bedrock_agreement_model_ids" {
  description = <<-EOT
    The foundation models whose agreements the account accepts. Exactly the
    models the code calls by default:

      anthropic.claude-opus-5-5  er-ai's DEFAULT_MODEL, and the inference
                                 profile the chart sets for er-server and
                                 for the web app's assistant and enrichment
      anthropic.claude-opus-5    frontend/src/lib/env.ts's default for
                                 ERWEB_ASSISTANT_MODEL and ERWEB_ENRICH_MODEL

    An org's chosen model is free-form, so an org that picks another model
    is refused by Bedrock until its id is added here. That refusal is the
    designed answer, since each entry accepts a usage-priced offer.
  EOT
  type        = list(string)
  default     = ["anthropic.claude-opus-5-5", "anthropic.claude-opus-5"]
}

resource "aws_bedrock_use_case_for_model_access" "this" {
  count = var.bedrock_submit_use_case_form && var.bedrock_use_case_form != null ? 1 : 0

  form_data = jsonencode({
    companyName         = var.bedrock_use_case_form.company_name
    companyWebsite      = var.bedrock_use_case_form.company_website
    intendedUsers       = var.bedrock_use_case_form.intended_users
    industryOption      = var.bedrock_use_case_form.industry
    otherIndustryOption = var.bedrock_use_case_form.other_industry
    useCases            = var.bedrock_use_case_form.use_cases
  })
}

# The offer token is read, not hardcoded. It is a signed blob over the current
# rate card, so a stale one would accept terms that are no longer the terms.
data "aws_bedrock_foundation_model_agreement_offers" "claude" {
  for_each = toset(var.bedrock_agreement_model_ids)

  model_id   = each.value
  offer_type = "PUBLIC"
}

resource "aws_bedrock_foundation_model_agreement" "claude" {
  for_each = toset(var.bedrock_agreement_model_ids)

  model_id    = each.value
  offer_token = data.aws_bedrock_foundation_model_agreement_offers.claude[each.key].offers[0].offer_token

  lifecycle {
    # The token is minted fresh on every read: two reads of the same model's
    # offer a few seconds apart returned different tokens (2026-12-06). Without
    # this, every plan after the first would show the agreement changing, and
    # tf-destroy-guard would refuse the core apply if the provider treated that
    # as a replace.
    ignore_changes = [offer_token]
  }

  # When the form is managed, file it first. An agreement for a model that
  # needs the form races it on a first apply and fails with the "fill out the
  # form" error. With count 0 this orders nothing.
  depends_on = [aws_bedrock_use_case_for_model_access.this]
}

output "bedrock_agreed_models" {
  description = "Foundation models whose Bedrock agreements this account manages."
  value       = sort(keys(aws_bedrock_foundation_model_agreement.claude))
}
