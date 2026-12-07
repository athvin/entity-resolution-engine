UPDATE public.contact_submissions
SET state = $3, failure = NULLIF($4, ''), due_at = NULL, updated_at = now()
WHERE id = $1 AND attempt = $2
  AND state IN ('sending', 'submitted', 'uncertain')
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
