CREATE TABLE IF NOT EXISTS public.tenant_catalog_roles (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  role_name text NOT NULL,
  password text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (org_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS tenant_catalog_roles_org ON public.tenant_catalog_roles (org_id);
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.tenant_catalog_roles'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.tenant_catalog_roles ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
  END IF;
END
$er$;
