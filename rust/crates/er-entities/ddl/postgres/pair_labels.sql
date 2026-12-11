CREATE TABLE IF NOT EXISTS public.pair_labels (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  rec_a_key text NOT NULL,
  rec_b_key text NOT NULL,
  verdict text NOT NULL CHECK (verdict IN ('match', 'no_match')),
  origin text NOT NULL DEFAULT 'human' CHECK (origin IN ('human', 'reviewer', 'llm')),
  labeled_by text NOT NULL,
  model_version text,
  score_at_label double precision,
  note text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, rec_a_key, rec_b_key)
);
CREATE UNIQUE INDEX IF NOT EXISTS pair_labels_dataset_pair ON public.pair_labels (dataset_id, rec_a_key, rec_b_key);
CREATE INDEX IF NOT EXISTS pair_labels_org_recent ON public.pair_labels (org_id, created_at);
CREATE INDEX IF NOT EXISTS pair_labels_dataset ON public.pair_labels (dataset_id, created_at);
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.pair_labels'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.pair_labels ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.pair_labels'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.pair_labels ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.pair_labels'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'verdict'
  ) THEN
    ALTER TABLE public.pair_labels ADD CHECK (verdict IN ('match', 'no_match')) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.pair_labels'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'origin'
  ) THEN
    ALTER TABLE public.pair_labels ADD CHECK (origin IN ('human', 'reviewer', 'llm')) NOT VALID;
  END IF;
END
$er$;
