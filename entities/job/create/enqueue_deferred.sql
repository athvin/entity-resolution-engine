INSERT INTO public.jobs (id, org_id, dataset_id, kind, priority, idempotency_key, params, created_by,
                         trace_context, not_before)
VALUES ($job_id, $org_id, $dataset_id, $kind, $priority, $idempotency_key, coalesce($params, '{}'::jsonb),
        $created_by, $trace_context, now() + make_interval(secs => $delay_seconds::bigint))
ON CONFLICT (org_id, idempotency_key) WHERE idempotency_key IS NOT NULL
  DO UPDATE SET kind = jobs.kind, updated_at = now()
RETURNING
  id,
  org_id,
  dataset_id,
  kind,
  params,
  state,
  priority,
  idempotency_key,
  run_id,
  attempt,
  max_attempts,
  error_class,
  error_detail,
  not_before,
  created_by,
  schedule_id,
  resource_class,
  trace_context,
  structural_fingerprint,
  policy_hash,
  image_digest,
  clear_number,
  owner_epoch,
  created_at,
  updated_at,
  started_at,
  finished_at
