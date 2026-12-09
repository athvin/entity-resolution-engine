INSERT INTO erweb.sessions (id, user_id, token_hash, expires_at, last_seen_at, absolute_expiry)
VALUES ($id, $user_id, $token_hash, clock_timestamp() +
       CASE WHEN $absolute THEN interval '12 hours' ELSE interval '720 hours' END,
       clock_timestamp(), $absolute)
