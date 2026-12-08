UPDATE public.config_job_orders SET is_tail = false, updated_at = now()
WHERE org_id = $org_id AND dataset_id = $dataset_id AND is_tail
RETURNING id, job_id, org_id, dataset_id, predecessor_job_id, require_success, is_tail, created_at, updated_at
