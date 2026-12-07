INSERT INTO public.tenant_catalog_roles (id, org_id, role_name, password)
VALUES ($id, $org_id, $role_name, $password)
ON CONFLICT (org_id) DO UPDATE
SET role_name = EXCLUDED.role_name, password = EXCLUDED.password, updated_at = now()
