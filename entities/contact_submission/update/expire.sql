UPDATE public.contact_submissions
SET state = 'uncertain', failure = 'missing_confirmation', due_at = NULL, updated_at = now()
WHERE state IN ('sending', 'submitted') AND due_at <= now()
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
