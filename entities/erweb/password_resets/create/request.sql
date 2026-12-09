INSERT INTO erweb.password_resets (id, user_id, token_hash, expires_at, created_at)
SELECT CAST($id AS text), CAST($user_id AS text), CAST($token_hash AS text), clock_timestamp() + interval '1 hour', clock_timestamp()
WHERE NOT EXISTS (
    SELECT 1 FROM erweb.password_resets WHERE user_id = $user_id
      AND created_at >= clock_timestamp() - interval '1 minute'
)
