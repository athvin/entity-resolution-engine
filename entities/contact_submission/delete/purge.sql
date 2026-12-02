DELETE FROM public.contact_submissions
WHERE state IN ('delivered', 'resolved') AND updated_at < now() - INTERVAL '30 days'
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
