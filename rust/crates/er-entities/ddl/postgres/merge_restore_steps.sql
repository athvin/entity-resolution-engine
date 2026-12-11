CREATE TABLE IF NOT EXISTS public.merge_restore_steps (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  merge_restore_id text NOT NULL REFERENCES merge_restores(id),
  seq bigint NOT NULL,
  kind text NOT NULL CHECK (kind IN ('never_assert', 'undelete', 'recreate', 'revert_master')),
  target_id text NOT NULL,
  status text NOT NULL DEFAULT 'in_flight' CHECK (status IN ('in_flight', 'done', 'failed')),
  outcome text,
  new_id text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE UNIQUE INDEX IF NOT EXISTS merge_restore_steps_seq ON public.merge_restore_steps (merge_restore_id, seq);
CREATE INDEX IF NOT EXISTS merge_restore_steps_org ON public.merge_restore_steps (org_id, dataset_id);
CREATE INDEX IF NOT EXISTS merge_restore_steps_dataset ON public.merge_restore_steps (dataset_id, merge_restore_id);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.merge_restore_steps ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_restore_steps', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_restore_steps enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.merge_restore_steps ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_restore_steps', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_restore_steps enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'merge_restore_id'
  ) THEN
    ALTER TABLE public.merge_restore_steps ADD FOREIGN KEY (merge_restore_id) REFERENCES merge_restores(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'merge_restore_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_restore_steps', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_restore_steps enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind'
  ) THEN
    ALTER TABLE public.merge_restore_steps ADD CHECK (kind IN ('never_assert', 'undelete', 'recreate', 'revert_master')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_restore_steps', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_restore_steps enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status'
  ) THEN
    ALTER TABLE public.merge_restore_steps ADD CHECK (status IN ('in_flight', 'done', 'failed')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_restore_steps'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'status';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_restore_steps', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_restore_steps enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
