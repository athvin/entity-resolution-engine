CREATE TABLE IF NOT EXISTS public.salesforce_oauth_states (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  salesforce_connection_id text NOT NULL REFERENCES salesforce_connections(id),
  state_sha256 text NOT NULL,
  code_verifier text NOT NULL,
  redirect_uri text NOT NULL,
  allow_automatic boolean NOT NULL,
  requested_by text NOT NULL,
  expires_at timestamptz NOT NULL,
  consumed_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE UNIQUE INDEX IF NOT EXISTS salesforce_oauth_states_state ON public.salesforce_oauth_states (state_sha256);
CREATE INDEX IF NOT EXISTS salesforce_oauth_states_org ON public.salesforce_oauth_states (org_id, salesforce_connection_id);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_oauth_states'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.salesforce_oauth_states ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_oauth_states'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_oauth_states', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_oauth_states enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.salesforce_oauth_states'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id'
  ) THEN
    ALTER TABLE public.salesforce_oauth_states ADD FOREIGN KEY (salesforce_connection_id) REFERENCES salesforce_connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.salesforce_oauth_states'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'salesforce_oauth_states', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.salesforce_oauth_states enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
