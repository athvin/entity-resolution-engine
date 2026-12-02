INSERT INTO public.contact_submissions (id, topic, name, reply_email, message)
VALUES ($1, $2, $3, $4, $5)
ON CONFLICT (id) DO NOTHING
RETURNING id, topic, name, reply_email, message, state, attempt, retry_count, due_at, failure, created_at, updated_at
