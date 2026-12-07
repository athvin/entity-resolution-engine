"""Offline contract for the production operator's invitation command."""
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import stat
import tempfile
import unittest
from unittest.mock import Mock, patch
import uuid

SCRIPT = Path(__file__).resolve().parents[1] / "issue-demo-invite.py"
spec = importlib.util.spec_from_file_location("issue_demo_invite", SCRIPT)
cli = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cli)


class InviteCommandTest(unittest.TestCase):
    def test_private_link_and_signed_audience(self):
        challenge, request_id = "example-server-challenge", str(uuid.uuid4())
        recipient = "demo@example.test"
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "invite"
            responses = [{"invite_id": request_id, "challenge": challenge},
                         {"invite_id": request_id, "expires_at": "test expiry"}]
            with (patch.object(cli, "post", side_effect=responses) as post,
                  patch.object(cli, "aws", return_value={"status": {"token": "proof"}}) as aws,
                  patch("sys.argv", [str(SCRIPT), recipient, "--output", str(output)]),
                  contextlib.redirect_stdout(io.StringIO()) as console):
                cli.main()
                token = output.read_text().strip().removeprefix("https://dupezero.com/invite/")
                self.assertEqual(stat.S_IMODE(os.stat(output).st_mode), 0o600)
                self.assertNotIn(token, console.getvalue())
                self.assertEqual(post.call_args_list[0].args[0], {
                    "action": "prepare", "email": recipient,
                    "invite_sha256": hashlib.sha256(token.encode()).hexdigest()})
                aws.assert_called_once_with("er-prodadmin", "eks", "get-token", "--cluster-name",
                                            "dupezero-demo-invite-" + hashlib.sha256(challenge.encode()).hexdigest())
                self.assertEqual(post.call_args_list[1].args[0], {
                    "action": "issue", "challenge": challenge, "proof": "proof"})
                with self.assertRaises(FileExistsError):
                    cli.main()
                self.assertEqual(post.call_count, 2)

    def test_reports_only_known_service_errors(self):
        cases = [
            (json.dumps({"message": "AWS identity verification unavailable"}), "regional STS"),
            (json.dumps({"message": "invitation could not be recorded"}), "database"),
            (json.dumps({"message": "private diagnostic"}), "HTTP 503"),
            ("<html>", "HTTP 503"),
        ]
        for payload, expected in cases:
            with self.subTest(expected=expected), patch.object(cli.http.client, "HTTPSConnection") as connect:
                response = Mock(status=503)
                response.read.return_value = payload.encode()
                connect.return_value.getresponse.return_value = response
                with self.assertRaisesRegex(ValueError, expected) as failure:
                    cli.post({"action": "issue"})
                self.assertNotIn("private diagnostic", str(failure.exception))
                response.read.assert_called_once_with(2048)


if __name__ == "__main__":
    unittest.main()
