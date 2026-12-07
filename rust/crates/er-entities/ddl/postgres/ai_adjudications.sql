CREATE TABLE IF NOT EXISTS public.ai_adjudications (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  job_id text NOT NULL,
  run_id text,
  review_id text NOT NULL,
  rec_a_key text NOT NULL,
  rec_b_key text NOT NULL,
  match_probability double precision,
  review_created_at timestamptz NOT NULL,
  outcome text NOT NULL CHECK (outcome IN ('decided', 'left', 'abstained')),
  verdict text CHECK (verdict IN ('match', 'no_match', 'skip')),
  confidence double precision,
  reasoning text,
  abstention text CHECK (abstention IN ('refused', 'truncated', 'unusable', 'no_record')),
  model text NOT NULL,
  input_tokens bigint NOT NULL,
  output_tokens bigint NOT NULL,
  resolution text CHECK (resolution IN ('match', 'no_match')),
  action_id text,
  decided_by text,
  overridden_by text,
  overridden_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, review_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS ai_adjudications_dataset_review ON public.ai_adjudications (dataset_id, review_id);
CREATE INDEX IF NOT EXISTS ai_adjudications_dataset_cursor ON public.ai_adjudications (dataset_id, review_created_at, review_id);
CREATE INDEX IF NOT EXISTS ai_adjudications_org ON public.ai_adjudications (org_id, dataset_id);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'outcome'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD CHECK (outcome IN ('decided', 'left', 'abstained')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'outcome';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'verdict'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD CHECK (verdict IN ('match', 'no_match', 'skip')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'verdict';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'abstention'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD CHECK (abstention IN ('refused', 'truncated', 'unusable', 'no_record')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'abstention';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'resolution'
  ) THEN
    ALTER TABLE public.ai_adjudications ADD CHECK (resolution IN ('match', 'no_match')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ai_adjudications'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'resolution';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'ai_adjudications', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.ai_adjudications enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
