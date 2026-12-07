# Issue a production demo workspace invitation

After the reviewed application and edge changes are deployed, an operator in the production `ProdAdmin` Identity Center permission set can issue a one-hour Admin invitation for `demo-login`. Run in your own authenticated terminal with AWS CLI v2 and Python 3.

```sh
aws sso login --profile er-prodadmin
private_dir=$(mktemp -d)
python3 scripts/issue-demo-invite.py recipient@example.com --output "$private_dir/invite.txt"
```

Supply the recipient's actual address. The command reserves a new file readable only by its owner and writes the link after DupeZero confirms issuance. Give the link directly to the recipient through a private channel. A new user chooses a password when accepting. An existing user signs in as the invited account first. A newer invitation for the same address supersedes a pending one. Manage existing workspace memberships in Members.

## Authorization and audit

DupeZero seals the address, invite token digest, creation time and random request ID into a five-minute challenge. The CLI uses the AWS IAM Authenticator token format to sign its digest as the audience. The web server asks the fixed regional STS endpoint to verify that signature and requires the exact production SSO role configured in the Helm values. AWS receives the audience digest. The bearer link stays on the operator's machine until delivery.

Use the invitation request ID printed by the CLI to find the application's `member.invite` audit event. The actor is the role session ARN returned by STS. The detail contains the AWS STS request ID from that response. A retry of the same approval retains the original receipt.

If identity verification is unavailable, check connectivity from er-web to regional STS in us-east-2. If the invitation could not be recorded, check the database and the `demo_invite.record_failed` event. An interrupted invocation can be repeated with a fresh output file. Keep bearer links and signed identity proofs out of logs and tickets.

## Rollback

Clear `web.demoInviteRoleArn` and roll out the web deployment to close issuance. Existing invitations expire one hour after their original challenge was prepared. Manage accepted memberships in the workspace.
