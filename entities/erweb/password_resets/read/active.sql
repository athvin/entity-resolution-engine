SELECT user_id FROM erweb.password_resets
WHERE token_hash = $token_hash AND used_at IS NULL AND expires_at > now()
