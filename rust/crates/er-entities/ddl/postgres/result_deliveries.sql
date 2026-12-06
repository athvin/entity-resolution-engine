CREATE TABLE IF NOT EXISTS public.result_deliveries (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  dataset_binding_id text NOT NULL REFERENCES dataset_bindings(id),
  connection_id text NOT NULL REFERENCES connections(id),
  run_id text NOT NULL,
  kind text NOT NULL CHECK (kind IN ('golden', 'duplicates', 'lineage', 'entity_events')),
  format text NOT NULL CHECK (format IN ('csv', 'jsonl', 'parquet')),
  snapshot bigint NOT NULL,
  config_version bigint,
  delivery_trigger text NOT NULL CHECK (delivery_trigger IN ('after_run', 'schedule', 'manual')),
  state text NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'sent', 'failed')),
  attempts bigint NOT NULL DEFAULT 0,
  job_id text,
  object_key text,
  manifest_key text,
  rows bigint,
  bytes bigint,
  sha256 text,
  error_class text CHECK (error_class IN ('access', 'transient', 'conflict', 'precondition', 'internal')),
  error_detail text,
  sent_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, dataset_binding_id, run_id, kind)
);
CREATE UNIQUE INDEX IF NOT EXISTS result_deliveries_once ON public.result_deliveries (dataset_id, dataset_binding_id, run_id, kind);
CREATE INDEX IF NOT EXISTS result_deliveries_binding ON public.result_deliveries (dataset_binding_id, created_at);
CREATE INDEX IF NOT EXISTS result_deliveries_dataset ON public.result_deliveries (dataset_id, created_at);
CREATE INDEX IF NOT EXISTS result_deliveries_org ON public.result_deliveries (org_id, created_at);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.result_deliveries ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.result_deliveries ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_binding_id'
  ) THEN
    ALTER TABLE public.result_deliveries ADD FOREIGN KEY (dataset_binding_id) REFERENCES dataset_bindings(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_binding_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id'
  ) THEN
    ALTER TABLE public.result_deliveries ADD FOREIGN KEY (connection_id) REFERENCES connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind'
  ) THEN
    ALTER TABLE public.result_deliveries ADD CHECK (kind IN ('golden', 'duplicates', 'lineage', 'entity_events')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'format'
  ) THEN
    ALTER TABLE public.result_deliveries ADD CHECK (format IN ('csv', 'jsonl', 'parquet')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'format';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'delivery_trigger'
  ) THEN
    ALTER TABLE public.result_deliveries ADD CHECK (delivery_trigger IN ('after_run', 'schedule', 'manual')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'delivery_trigger';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state'
  ) THEN
    ALTER TABLE public.result_deliveries ADD CHECK (state IN ('queued', 'sent', 'failed')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'error_class'
  ) THEN
    ALTER TABLE public.result_deliveries ADD CHECK (error_class IN ('access', 'transient', 'conflict', 'precondition', 'internal')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.result_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'error_class';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'result_deliveries', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.result_deliveries enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
