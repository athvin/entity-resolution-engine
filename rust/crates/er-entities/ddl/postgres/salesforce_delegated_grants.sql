CREATE TABLE IF NOT EXISTS public.salesforce_delegated_grants (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  salesforce_connection_id text NOT NULL REFERENCES salesforce_connections(id),
  sf_org_id text NOT NULL,
  sf_user_id text NOT NULL,
  sf_username text,
  refresh_token text NOT NULL,
  scopes text NOT NULL,
  allow_automatic boolean NOT NULL,
  status text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'revoked')),
  authorized_by text NOT NULL,
  revoked_reason text,
  revoked_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS salesforce_delegated_grants_connection ON public.salesforce_delegated_grants (org_id, salesforce_connection_id, status);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.salesforce_delegated_grants ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_delegated_grants', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_delegated_grants enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id'
  ) THEN
    ALTER TABLE public.salesforce_delegated_grants ADD FOREIGN KEY (salesforce_connection_id) REFERENCES salesforce_connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_delegated_grants', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_delegated_grants enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status'
  ) THEN
    ALTER TABLE public.salesforce_delegated_grants ADD CHECK (status IN ('active', 'revoked')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_delegated_grants'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_delegated_grants', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_delegated_grants enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
