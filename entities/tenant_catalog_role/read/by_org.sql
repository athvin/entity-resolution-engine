SELECT id, org_id, role_name, password, created_at, updated_at
FROM public.tenant_catalog_roles
WHERE org_id = $org_id
