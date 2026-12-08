UPDATE erweb.password_resets SET used_at = clock_timestamp()
WHERE token_hash = $token_hash AND user_id = $user_id AND used_at IS NULL AND expires_at > clock_timestamp()
