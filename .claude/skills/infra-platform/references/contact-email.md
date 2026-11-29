# DupeZero contact email

| Address | Use |
|---|---|
| `info@dupezero.com` | General inquiries, demos, pricing, privacy and legal |
| `support@dupezero.com` | Product, API and account help, and security reports |
| `sales@dupezero.com` | Legacy Workspace alias for `info@` |
| `notifications@dupezero.com` | SES sender and Workspace alias for `support@` |

Athvin reviews both inboxes each weekday, replies from the addressed inbox, and
uses the Gmail starred list to track threads awaiting a reply. The internal
first-response target is the next business day. Use Workspace delegation for
backup coverage when a second owner is available.

## Bring up production

1. Verify the two Workspace accounts and aliases with mail from an external
   provider and replies from the two primary addresses. Preserve Google's apex
   MX and DKIM and the existing SES MAIL FROM MX, SPF and DKIM. Verify DMARC
   alignment using received message headers for both senders.
2. Apply the production Terraform and confirm the contact delivery SQS
   subscription and SES production sending access in `us-east-2`. Verify that
   the operator actually receives an alert from the existing `er-alerts` topic.
3. Set `erserver.email.apiBackend` to `ses` and
   `erserver.email.contactQueueUrl` to the production
   `contact_delivery_queue_url` output. Send a real invite and password reset
   to a test account. Open the links and confirm replies arrive at support.
4. With the deployment owner, enable `web.contactIntakeEnabled`. Submit both
   topics while signed out. Record the two receipt IDs and verify that both
   messages arrive, are addressed to the expected inbox, and can be replied to
   from that inbox. On failure set `web.contactIntakeEnabled` back to false.
   Accepted submissions continue draining and both direct addresses remain visible.

## Recover a submission

Use the receipt ID from the visitor or the production message
`contact submission needs operator follow-up`. With operator credentials,
`GET /v1/contact-submissions/{receipt}` shows the state and original message.
Keep the reply address and message out of incident tickets and command
transcripts.

Check the destination mailbox and SES events for that attempt. If the message
is confirmed undelivered, send the JSON string
`"retry_after_verifying_undelivered"` to
`POST /v1/contact-submissions/{receipt}`. If delivery was completed manually,
send `"resolve_after_manual_delivery"` to the same endpoint. Duplicate browser
submissions reuse their receipt. An unconfirmed SES attempt stays recoverable
without sending a second copy automatically.
