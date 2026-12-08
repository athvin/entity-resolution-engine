CREATE TABLE IF NOT EXISTS public.source_activations (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  source text NOT NULL,
  base_version bigint NOT NULL,
  config_version_id text NOT NULL REFERENCES config_versions(id),
  request_key_hash text NOT NULL,
  request_hash text NOT NULL,
  delivery_id text NOT NULL,
  train_job_id text REFERENCES jobs(id),
  rebuild_job_id text REFERENCES jobs(id),
  sample_job_id text NOT NULL REFERENCES jobs(id),
  created_by text NOT NULL,
  projection_retry_at timestamptz,
  projected_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, created_by, request_key_hash)
);
CREATE INDEX IF NOT EXISTS source_activations_pending_projection ON public.source_activations (id) WHERE projected_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS source_activations_retry ON public.source_activations (dataset_id, created_by, request_key_hash);
CREATE INDEX IF NOT EXISTS source_activations_org ON public.source_activations (org_id, dataset_id, id);
CREATE INDEX IF NOT EXISTS source_activations_train ON public.source_activations (train_job_id) WHERE train_job_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS source_activations_rebuild ON public.source_activations (rebuild_job_id) WHERE rebuild_job_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS source_activations_sample ON public.source_activations (sample_job_id);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'config_version_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (config_version_id) REFERENCES config_versions(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'config_version_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'train_job_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (train_job_id) REFERENCES jobs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'train_job_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'rebuild_job_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (rebuild_job_id) REFERENCES jobs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'rebuild_job_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'sample_job_id'
  ) THEN
    ALTER TABLE public.source_activations ADD FOREIGN KEY (sample_job_id) REFERENCES jobs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.source_activations'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'sample_job_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'source_activations', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.source_activations enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
