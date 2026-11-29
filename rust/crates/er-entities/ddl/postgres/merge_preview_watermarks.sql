CREATE TABLE IF NOT EXISTS public.merge_preview_watermarks (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  run_snapshot_end bigint NOT NULL,
  run_id text NOT NULL,
  lake_snapshot bigint NOT NULL,
  job_id text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS merge_preview_watermarks_dataset ON public.merge_preview_watermarks (dataset_id);
CREATE INDEX IF NOT EXISTS merge_preview_watermarks_org ON public.merge_preview_watermarks (org_id, dataset_id);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_watermarks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.merge_preview_watermarks ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_watermarks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_preview_watermarks', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_preview_watermarks enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.merge_preview_watermarks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.merge_preview_watermarks ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_watermarks'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'merge_preview_watermarks', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.merge_preview_watermarks enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
