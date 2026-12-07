UPDATE public.contact_submissions
SET state = 'sending', attempt = attempt + 1, retry_count = retry_count + 1,
    failure = NULL, due_at = now() + INTERVAL '1 minute', updated_at = now()
WHERE id = (
    SELECT id FROM public.contact_submissions
    WHERE state = 'pending' AND (due_at IS NULL OR due_at <= now())
    ORDER BY created_at, id
    FOR UPDATE SKIP LOCKED
    LIMIT 1
)
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
