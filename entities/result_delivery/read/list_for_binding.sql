SELECT
  d.id,
  d.dataset_binding_id,
  d.connection_id,
  d.run_id,
  d.kind,
  d.format,
  d.snapshot,
  d.config_version,
  d.delivery_trigger,
  CASE
    WHEN d.state = 'queued' AND j.state IN ('failed', 'canceled') THEN 'failed'
    ELSE d.state
  END AS state,
  d.attempts,
  d.job_id,
  d.object_key,
  d.manifest_key,
  d.rows,
  d.bytes,
  d.sha256,
  CASE
    WHEN d.state = 'queued' AND j.state IN ('failed', 'canceled') THEN 'internal'
    ELSE d.error_class
  END AS error_class,
  CASE
    WHEN d.state = 'queued' AND j.state IN ('failed', 'canceled')
      THEN COALESCE(j.error_detail, 'the delivery job was ' || j.state || ' before it recorded an outcome')
    ELSE d.error_detail
  END AS error_detail,
  d.sent_at,
  d.created_at,
  d.updated_at
FROM public.result_deliveries AS d
LEFT JOIN public.jobs AS j ON j.id = d.job_id
WHERE d.dataset_id = $dataset_id AND d.dataset_binding_id = $binding_id
ORDER BY d.created_at DESC, d.id DESC
LIMIT $limit
