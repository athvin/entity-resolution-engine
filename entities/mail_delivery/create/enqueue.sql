INSERT INTO public.mail_deliveries
  (id, job_id, org_id, recipient, template, params)
VALUES ($id, $job_id, $org_id, $recipient, $template, $params)
ON CONFLICT (job_id, recipient, template) DO NOTHING
RETURNING id, job_id, org_id, recipient, template, params, state, attempt, max_attempts,
          next_attempt_at, error, sent_at, created_at, updated_at
