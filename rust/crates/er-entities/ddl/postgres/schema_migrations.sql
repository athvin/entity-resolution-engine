CREATE TABLE IF NOT EXISTS public.schema_migrations (
  id text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  catalog_hash text NOT NULL,
  kind text NOT NULL CHECK (kind IN ('applied', 'verified')),
  relation text,
  statement text,
  applied_by text NOT NULL,
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS schema_migrations_created_at ON public.schema_migrations (created_at);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.schema_migrations'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind'
  ) THEN
    ALTER TABLE public.schema_migrations ADD CHECK (kind IN ('applied', 'verified')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.schema_migrations'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'schema_migrations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.schema_migrations enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
