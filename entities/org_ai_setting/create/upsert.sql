INSERT INTO public.org_ai_settings (id, org_id, enabled, model, own_key, updated_by)
VALUES ($id, $org_id, $enabled, $model, $own_key, $updated_by)
ON CONFLICT (org_id) DO UPDATE
SET enabled = EXCLUDED.enabled, model = EXCLUDED.model, own_key = EXCLUDED.own_key,
    updated_by = EXCLUDED.updated_by, updated_at = now()
RETURNING id, org_id, enabled, model, own_key, updated_by, created_at, updated_at
