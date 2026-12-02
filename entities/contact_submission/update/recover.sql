UPDATE public.contact_submissions
SET state = $2, retry_count = 0, due_at = NULL, failure = NULL, updated_at = now()
WHERE id = $1 AND state IN ('failed', 'uncertain')
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
