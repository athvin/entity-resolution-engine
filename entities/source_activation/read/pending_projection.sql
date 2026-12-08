SELECT id, dataset_id FROM public.source_activations
WHERE projected_at IS NULL
ORDER BY id
LIMIT 32
