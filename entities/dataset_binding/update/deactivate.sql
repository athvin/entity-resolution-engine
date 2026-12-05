UPDATE public.dataset_bindings
SET active = false, updated_at = now()
WHERE dataset_id = $dataset_id AND id = $binding_id AND active
