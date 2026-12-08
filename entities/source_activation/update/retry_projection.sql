UPDATE public.source_activations
SET projection_retry_at = now() + INTERVAL '30 seconds', updated_at = now()
WHERE id = $id AND dataset_id = $dataset_id AND projected_at IS NULL
