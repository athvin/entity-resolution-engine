SELECT predecessor.id
FROM public.config_job_orders ordered
JOIN public.jobs predecessor ON predecessor.id = ordered.predecessor_job_id
  AND predecessor.org_id = ordered.org_id AND predecessor.dataset_id = ordered.dataset_id
WHERE ordered.job_id = $id AND ordered.require_success
  AND predecessor.state IN ('failed', 'canceled')
