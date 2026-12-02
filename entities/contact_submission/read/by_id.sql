SELECT id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
FROM public.contact_submissions
WHERE id = $1
