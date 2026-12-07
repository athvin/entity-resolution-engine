CREATE TABLE IF NOT EXISTS public.dataset_bindings (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  connection_id text NOT NULL REFERENCES connections(id),
  direction text NOT NULL CHECK (direction IN ('ingress', 'egress')),
  source text,
  read_spec jsonb,
  cadence text,
  schedule_id text REFERENCES schedules(id),
  result_kinds jsonb,
  format text,
  delivery_trigger text,
  path_template text,
  last_polled_at timestamptz,
  active boolean NOT NULL DEFAULT true,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS dataset_bindings_dataset ON public.dataset_bindings (dataset_id, created_at);
CREATE INDEX IF NOT EXISTS dataset_bindings_org ON public.dataset_bindings (org_id, created_at);
CREATE INDEX IF NOT EXISTS dataset_bindings_connection ON public.dataset_bindings (connection_id);
CREATE UNIQUE INDEX IF NOT EXISTS dataset_bindings_one_per_source ON public.dataset_bindings (dataset_id, source) WHERE direction = 'ingress' AND active;
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.dataset_bindings ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'dataset_bindings', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.dataset_bindings enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.dataset_bindings ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'dataset_bindings', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.dataset_bindings enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id'
  ) THEN
    ALTER TABLE public.dataset_bindings ADD FOREIGN KEY (connection_id) REFERENCES connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'dataset_bindings', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.dataset_bindings enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'direction'
  ) THEN
    ALTER TABLE public.dataset_bindings ADD CHECK (direction IN ('ingress', 'egress')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'direction';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'dataset_bindings', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.dataset_bindings enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'schedule_id'
  ) THEN
    ALTER TABLE public.dataset_bindings ADD FOREIGN KEY (schedule_id) REFERENCES schedules(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.dataset_bindings'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'schedule_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'dataset_bindings', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.dataset_bindings enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
