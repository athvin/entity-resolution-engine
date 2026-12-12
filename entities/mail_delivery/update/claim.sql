UPDATE public.mail_deliveries
SET attempt = attempt + 1, updated_at = now()
WHERE id = (
  SELECT d.id FROM public.mail_deliveries d
  WHERE d.state = 'pending'
    AND (d.next_attempt_at IS NULL OR d.next_attempt_at <= now())
  ORDER BY d.created_at, d.id
  FOR UPDATE SKIP LOCKED
  LIMIT 1)
RETURNING id, job_id, org_id, recipient, template, params, state, attempt, max_attempts,
          next_attempt_at, error, sent_at, created_at, updated_at
