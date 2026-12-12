UPDATE public.mail_deliveries
SET state = CASE
              WHEN $delivered THEN 'sent'
              WHEN $retryable AND attempt < max_attempts THEN 'pending'
              ELSE 'failed'
            END,
    next_attempt_at = CASE
                        WHEN NOT $delivered AND $retryable AND attempt < max_attempts
                        THEN now() + make_interval(
                               secs => least(300, 5 * power(2, greatest(attempt - 1, 0)))::int)
                        ELSE next_attempt_at
                      END,
    error = $error,
    sent_at = CASE WHEN $delivered THEN now() ELSE sent_at END,
    updated_at = now()
WHERE id = $delivery_id
RETURNING id, job_id, org_id, recipient, template, params, state, attempt, max_attempts,
          next_attempt_at, error, sent_at, created_at, updated_at
