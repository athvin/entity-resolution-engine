INSERT INTO public.org_ai_settings (id, org_id, enabled, model, own_key, updated_by, updated_at)
VALUES ($id, $org_id, $enabled, $model, $own_key, $updated_by, $updated_at)
ON CONFLICT (org_id) DO NOTHING
