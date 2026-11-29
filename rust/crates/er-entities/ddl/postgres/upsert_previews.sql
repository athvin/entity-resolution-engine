CREATE TABLE IF NOT EXISTS public.upsert_previews (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  salesforce_connection_id text NOT NULL REFERENCES salesforce_connections(id),
  object text NOT NULL CHECK (object IN ('Lead', 'Contact', 'Account')),
  entity_id text NOT NULL,
  external_id_field text NOT NULL,
  external_id_value text NOT NULL,
  anchor_record_key text NOT NULL,
  fields jsonb NOT NULL,
  fingerprint text NOT NULL,
  lake_snapshot bigint NOT NULL,
  origin_run_id text NOT NULL,
  upsert_policy_id text NOT NULL REFERENCES upsert_policies(id),
  status text NOT NULL DEFAULT 'planned' CHECK (status IN ('planned', 'approved', 'rejected', 'superseded')),
  decided_by text,
  decided_at timestamptz,
  decision_reason text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE UNIQUE INDEX IF NOT EXISTS upsert_previews_fingerprint ON public.upsert_previews (dataset_id, fingerprint);
CREATE INDEX IF NOT EXISTS upsert_previews_dataset ON public.upsert_previews (org_id, dataset_id, status, id);
CREATE INDEX IF NOT EXISTS upsert_previews_entity ON public.upsert_previews (dataset_id, entity_id, salesforce_connection_id, object);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.upsert_previews ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.upsert_previews ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id'
  ) THEN
    ALTER TABLE public.upsert_previews ADD FOREIGN KEY (salesforce_connection_id) REFERENCES salesforce_connections(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'salesforce_connection_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'object'
  ) THEN
    ALTER TABLE public.upsert_previews ADD CHECK (object IN ('Lead', 'Contact', 'Account')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'object';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'upsert_policy_id'
  ) THEN
    ALTER TABLE public.upsert_previews ADD FOREIGN KEY (upsert_policy_id) REFERENCES upsert_policies(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'upsert_policy_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status'
  ) THEN
    ALTER TABLE public.upsert_previews ADD CHECK (status IN ('planned', 'approved', 'rejected', 'superseded')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.upsert_previews'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'upsert_previews', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.upsert_previews enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
