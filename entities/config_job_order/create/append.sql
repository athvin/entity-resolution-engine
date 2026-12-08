INSERT INTO public.config_job_orders (id, job_id, org_id, dataset_id, predecessor_job_id, require_success, is_tail)
VALUES ($id, $job_id, $org_id, $dataset_id, $predecessor_job_id, $require_success, true)
