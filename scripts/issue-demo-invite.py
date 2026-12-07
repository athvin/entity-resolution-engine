"""Issue a DupeZero demo-login Admin invite using an authenticated ProdAdmin profile."""

import argparse
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import time
import uuid


HOST = "dupezero.com"
REGION = "us-east-2"


def aws(profile, *args):
    result = subprocess.run(
        ["aws", "--profile", profile, "--region", REGION, "--no-cli-pager", *args, "--output", "json"],
        env={**os.environ, "AWS_STS_REGIONAL_ENDPOINTS": "regional"}, text=True, capture_output=True, check=True, timeout=30,
    )
    return json.loads(result.stdout)


def post(body):
    # Pin the production origin. HTTPSConnection never follows redirects.
    connection = http.client.HTTPSConnection(HOST, timeout=10)
    try:
        connection.request("POST", "/api/demo-invite", body=json.dumps(body),
                           headers={"Content-Type": "application/json"})
        response = connection.getresponse()
        if response.status == 404:
            raise ValueError("Invitation approval unavailable. Check the production rollout and your ProdAdmin SSO session.")
        if response.status == 409:
            raise ValueError("Workspace or membership conflict. Check the demo workspace roster.")
        if response.status == 503:
            try:
                body = json.loads(response.read(2048))
            except (ValueError, UnicodeError):
                body = None
            message = body.get("message") if isinstance(body, dict) else None
            if message == "AWS identity verification unavailable":
                raise ValueError("AWS identity verification is unavailable. Check regional STS connectivity.")
            if message == "invitation could not be recorded":
                raise ValueError("DupeZero could not save the invitation. Check the workspace database and audit logs.")
        if response.status != 200:
            raise ValueError(f"DupeZero refused the invitation request (HTTP {response.status}).")
        return json.loads(response.read(4096))
    finally:
        connection.close()


def issue(email, profile, token):
    prepared = post({"action": "prepare", "email": email,
                     "invite_sha256": hashlib.sha256(token.encode()).hexdigest()})
    request_id = str(uuid.UUID(prepared["invite_id"]))
    challenge = prepared["challenge"]
    if not isinstance(challenge, str) or not 1 <= len(challenge) <= 1200:
        raise ValueError("DupeZero returned an invalid challenge.")
    audience = "dupezero-demo-invite-" + hashlib.sha256(challenge.encode()).hexdigest()
    # get-token signs the STS request locally with the current SSO session.
    proof = aws(profile, "eks", "get-token", "--cluster-name", audience)["status"]["token"]
    approval = {"action": "issue", "challenge": challenge, "proof": proof}
    for attempt in range(3):
        try:
            receipt = post(approval)
            break
        except (OSError, http.client.HTTPException):
            if attempt == 2:
                raise
            time.sleep(1)
    if receipt.get("invite_id") != request_id:
        raise ValueError("DupeZero returned a different invitation ID.")
    return request_id, receipt["expires_at"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("email")
    parser.add_argument("--profile", default="er-prodadmin")
    parser.add_argument("--output", required=True, type=Path, help="new private file for the invitation link")
    args = parser.parse_args()
    email = args.email.strip().lower()
    if len(email) > 200 or not re.fullmatch(r"[^@\s]+@[^@\s]+\.[^@\s]+", email):
        parser.error("enter the recipient's email address")
    # Reserve a new private file before signing anything. Only the digest of
    # the invitation token leaves this process, until the recipient uses it.
    fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w") as output:
        try:
            token = secrets.token_urlsafe(32)
            request_id, expires = issue(email, args.profile, token)
            output.write(f"https://{HOST}/invite/{token}\n")
            output.flush()
        except BaseException:
            args.output.unlink(missing_ok=True)
            raise
    print(f"Invite issued. Private link: {args.output}. Expires {expires}. Request {request_id}.")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, KeyError, http.client.HTTPException, subprocess.SubprocessError) as error:
        sys.exit(str(error))
