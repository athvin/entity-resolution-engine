UPDATE public.dataset_bindings
SET last_polled_at = now(), updated_at = now()
WHERE id = $binding_id AND active
