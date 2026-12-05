UPDATE public.result_deliveries
SET state = 'failed',
    attempts = attempts + 1,
    error_class = $error_class,
    error_detail = $error_detail,
    updated_at = now()
WHERE dataset_id = $dataset_id AND id = $delivery_id AND state = 'queued' AND job_id = $job_id
