INSERT INTO erweb.sessions (id, user_id, token_hash, expires_at, last_seen_at, absolute_expiry)
VALUES ($id, $user_id, $token_hash, clock_timestamp() + interval '720 hours', clock_timestamp(), FALSE)
