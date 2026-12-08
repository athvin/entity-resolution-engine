UPDATE public.source_activations
SET projected_at = now(), updated_at = now()
WHERE id = $id AND dataset_id = $dataset_id AND projected_at IS NULL
