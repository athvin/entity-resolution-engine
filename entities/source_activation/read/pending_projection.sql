SELECT id, dataset_id FROM public.source_activations
WHERE projected_at IS NULL AND (projection_retry_at IS NULL OR projection_retry_at <= now())
ORDER BY updated_at, id
LIMIT 32
