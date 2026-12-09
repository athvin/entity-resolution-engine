SELECT id, org, email FROM erweb.invites
WHERE token_hash = $token_hash AND accepted_at IS NULL AND expires_at > clock_timestamp()
FOR UPDATE
