SELECT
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
FROM public.jobs
WHERE org_id = $org_id
  AND dataset_id IS NOT DISTINCT FROM $dataset_id
  AND kind = $kind
  AND (idempotency_key = $idempotency_family
       OR starts_with(idempotency_key, $idempotency_family || ':after:'))
ORDER BY created_at DESC, id DESC
LIMIT 1
