CREATE TABLE IF NOT EXISTS public.matching_models (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  name text NOT NULL,
  version bigint NOT NULL,
  entity_type text NOT NULL DEFAULT 'person' CHECK (entity_type IN ('person', 'account')),
  model_json text NOT NULL,
  model_hash text NOT NULL,
  model_version_label text NOT NULL,
  tf_snapshot_id text,
  state text NOT NULL DEFAULT 'draft' CHECK (state IN ('draft', 'active', 'archived')),
  provenance jsonb NOT NULL DEFAULT '{}'::jsonb,
  created_by text NOT NULL,
  activated_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, name, version)
);
CREATE UNIQUE INDEX IF NOT EXISTS matching_models_dataset_name_version ON public.matching_models (dataset_id, name, version);
CREATE INDEX IF NOT EXISTS matching_models_org_state ON public.matching_models (org_id, state);
CREATE UNIQUE INDEX IF NOT EXISTS matching_models_one_active_per_dataset_name ON public.matching_models (dataset_id, name) WHERE state = 'active';
CREATE INDEX IF NOT EXISTS matching_models_dataset ON public.matching_models (dataset_id, state);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.matching_models ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'matching_models', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.matching_models enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.matching_models ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'matching_models', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.matching_models enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'entity_type'
  ) THEN
    ALTER TABLE public.matching_models ADD CHECK (entity_type IN ('person', 'account')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'entity_type';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'matching_models', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.matching_models enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state'
  ) THEN
    ALTER TABLE public.matching_models ADD CHECK (state IN ('draft', 'active', 'archived')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.matching_models'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'matching_models', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.matching_models enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
CREATE TABLE IF NOT EXISTS public.matching_models_history (
  history_id bigserial NOT NULL,
  row_id text NOT NULL,
  op text NOT NULL CHECK (op IN ('insert', 'update', 'delete')),
  changed_at timestamptz NOT NULL DEFAULT now(),
  actor text NOT NULL,
  old_row jsonb,
  new_row jsonb,
  PRIMARY KEY (history_id)
);
CREATE INDEX IF NOT EXISTS matching_models_history_row_id ON public.matching_models_history (row_id);
CREATE INDEX IF NOT EXISTS matching_models_history_changed_at ON public.matching_models_history (changed_at);
CREATE OR REPLACE TRIGGER er_history_matching_models
  AFTER INSERT OR UPDATE OR DELETE ON public.matching_models
  FOR EACH ROW EXECUTE FUNCTION public.er_history('matching_models_history');
