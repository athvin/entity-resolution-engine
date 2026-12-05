SELECT id, org_id, enabled, model, own_key, updated_by, created_at, updated_at
FROM public.org_ai_settings
WHERE org_id = $org_id
