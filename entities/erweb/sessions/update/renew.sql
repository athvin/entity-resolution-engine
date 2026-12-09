UPDATE erweb.sessions AS s
SET last_seen_at = clock_timestamp(),
    expires_at = CASE WHEN s.absolute_expiry THEN s.expires_at ELSE clock_timestamp() + interval '720 hours' END
FROM (
    WITH locked AS MATERIALIZED (
        SELECT candidate.id, candidate.expires_at FROM erweb.sessions AS candidate
        JOIN erweb.users AS u ON u.id = candidate.user_id
        WHERE candidate.token_hash = $token_hash AND u.disabled_at IS NULL
          AND candidate.expires_at > clock_timestamp()
          AND candidate.last_seen_at < clock_timestamp() - interval '1 hour'
        FOR UPDATE OF candidate
    )
    SELECT locked.id FROM locked WHERE locked.expires_at > clock_timestamp()
) AS due
WHERE s.id = due.id
