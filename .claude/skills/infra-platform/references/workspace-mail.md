# DupeZero inbound email

Google Workspace receives mail for `dupezero.com`. The existing apex MX routes it to Google. SES uses a separate custom MAIL FROM domain for outbound application messages.

| Directory alias | Existing Gmail inbox |
|---|---|
| sales@dupezero.com | info@dupezero.com |
| notifications@dupezero.com | support@dupezero.com |

Athvin monitors both primary inboxes each weekday. A reply to general mail should come from `info@` and a reply to a support request from `support@`.

## Apply the Directory aliases

Use the operator bootstrap stack at `infra/terraform/bootstrap/workspace-mail`. CI validates it without credentials. Its live plan needs the Workspace Directory, which is outside the AWS deployment role's authority. The S3 backend uses the existing account state bucket and a dedicated state key.

1. Verify both primary addresses have active Gmail mailboxes in the Google Admin console. A missing license or a suspended account stops the plan.
2. Use an authorized Workspace admin session to provide a short-lived `GOOGLEWORKSPACE_ACCESS_TOKEN` in the process environment. The lookup needs `https://www.googleapis.com/auth/admin.directory.user.readonly`. Managing the two aliases needs `https://www.googleapis.com/auth/admin.directory.user.alias`. The Google token stays in the process environment. Select an AWS profile with access to the state key.
3. From the stack directory run the commands below. The plan looks up each primary mailbox by address and reads only the fields needed for the checks. It imports an existing alias when the intended inbox already owns it. An address assigned elsewhere requires the mailbox owner's routing decision.

```sh
terraform init -lockfile=readonly
terraform plan -out=.terraform/mail.tfplan
terraform apply .terraform/mail.tfplan
rm .terraform/mail.tfplan
```

4. Send an external message to each of the two primary addresses and both aliases. Check the receiving inboxes and reply from the appropriate primary address. Verify From and authentication results on the external recipient's copy. Record the outcome in issue #1392 using addresses and pass/fail only.

[Directory alias operations](https://developers.google.com/workspace/admin/directory/v1/guides/manage-user-aliases) and [Directory OAuth scopes](https://developers.google.com/workspace/admin/directory/v1/guides/authorizing) describe the access the operator grants.
