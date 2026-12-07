WITH latest AS (
  SELECT DISTINCT ON (dataset_binding_id) dataset_binding_id, run_id
  FROM public.result_deliveries
  WHERE dataset_id = $dataset_id
  ORDER BY dataset_binding_id, created_at DESC, id DESC
)
SELECT
  d.dataset_binding_id,
  d.run_id,
  d.kind,
  CASE
    WHEN d.state = 'queued' AND j.state IN ('failed', 'canceled') THEN 'failed'
    ELSE d.state
  END AS state,
  CASE
    WHEN d.state = 'queued' AND j.state IN ('failed', 'canceled') THEN 'internal'
    ELSE d.error_class
  END AS error_class,
  d.updated_at
FROM public.result_deliveries AS d
JOIN latest AS l ON l.dataset_binding_id = d.dataset_binding_id AND l.run_id = d.run_id
LEFT JOIN public.jobs AS j ON j.id = d.job_id
WHERE d.dataset_id = $dataset_id
ORDER BY d.dataset_binding_id, d.kind
