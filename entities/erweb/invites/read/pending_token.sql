SELECT org, email, expires_at FROM erweb.invites
WHERE token_hash = $token_hash AND accepted_at IS NULL
