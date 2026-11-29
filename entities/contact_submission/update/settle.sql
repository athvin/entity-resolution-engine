UPDATE public.contact_submissions
SET state = CASE
        WHEN $3 = 'retry' AND retry_count < 4 THEN 'pending'
        WHEN $3 = 'retry' THEN 'failed'
        ELSE $3
    END,
    due_at = CASE
        WHEN $3 = 'submitted' THEN now() + INTERVAL '15 minutes'
        WHEN $3 = 'retry' AND retry_count < 4 THEN now() + retry_count * INTERVAL '1 minute'
        ELSE NULL
    END,
    failure = NULLIF($4, ''),
    updated_at = now()
WHERE id = $1 AND attempt = $2 AND state = 'sending'
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
