CREATE TABLE IF NOT EXISTS public.salesforce_connections (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  name text NOT NULL,
  instance_url text NOT NULL,
  auth_kind text NOT NULL,
  client_id text NOT NULL,
  client_secret text NOT NULL,
  api_version text NOT NULL,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (org_id, name)
);
CREATE UNIQUE INDEX IF NOT EXISTS salesforce_connections_org_name ON public.salesforce_connections (org_id, name);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_connections'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.salesforce_connections ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_connections'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_connections', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_connections enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
