UPDATE public.datasets SET sample = true, updated_at = now()
WHERE id = $id AND org_id = $org_id
