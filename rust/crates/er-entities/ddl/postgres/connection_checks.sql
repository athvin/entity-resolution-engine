CREATE TABLE IF NOT EXISTS public.connection_checks (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  connection_id text NOT NULL REFERENCES connections(id),
  claimed_at timestamptz,
  finished_at timestamptz,
  ok boolean,
  detail text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS connection_checks_org ON public.connection_checks (org_id, created_at);
CREATE INDEX IF NOT EXISTS connection_checks_waiting ON public.connection_checks (created_at) WHERE claimed_at IS NULL;
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.connection_checks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.connection_checks ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.connection_checks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'connection_checks', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.connection_checks enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.connection_checks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id'
  ) THEN
    ALTER TABLE public.connection_checks ADD FOREIGN KEY (connection_id) REFERENCES connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.connection_checks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'connection_checks', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.connection_checks enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
