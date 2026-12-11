CREATE TABLE IF NOT EXISTS public.merge_preview_journal (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  merge_preview_id text NOT NULL REFERENCES merge_previews(id),
  from_status text,
  to_status text NOT NULL,
  fingerprint text NOT NULL,
  actor text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS merge_preview_journal_preview ON public.merge_preview_journal (dataset_id, merge_preview_id, id);
CREATE INDEX IF NOT EXISTS merge_preview_journal_org ON public.merge_preview_journal (org_id, dataset_id);
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_journal'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.merge_preview_journal ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_journal'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.merge_preview_journal ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.merge_preview_journal'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'merge_preview_id'
  ) THEN
    ALTER TABLE public.merge_preview_journal ADD FOREIGN KEY (merge_preview_id) REFERENCES merge_previews(id) NOT VALID;
  END IF;
END
$er$;
