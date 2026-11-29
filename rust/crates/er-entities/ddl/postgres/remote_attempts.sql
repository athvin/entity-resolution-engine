CREATE TABLE IF NOT EXISTS public.remote_attempts (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text NOT NULL REFERENCES datasets(id),
  job_id text NOT NULL REFERENCES jobs(id),
  task_instance_id text NOT NULL REFERENCES task_instances(id),
  launch bigint NOT NULL,
  binding_generation bigint NOT NULL,
  namespace text NOT NULL,
  session_id text,
  request_id text,
  commit_request_id text,
  phase text NOT NULL CHECK (phase IN ('opening', 'active', 'committing', 'unknown', 'committed', 'rolled_back', 'not_executed')),
  released_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (dataset_id, task_instance_id, launch)
);
CREATE UNIQUE INDEX IF NOT EXISTS remote_attempts_dataset_unresolved ON public.remote_attempts (dataset_id) WHERE released_at IS NULL;
CREATE INDEX IF NOT EXISTS remote_attempts_org ON public.remote_attempts (org_id);
CREATE INDEX IF NOT EXISTS remote_attempts_dataset_history ON public.remote_attempts (dataset_id, created_at);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.remote_attempts ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'remote_attempts', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.remote_attempts enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.remote_attempts ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'remote_attempts', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.remote_attempts enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'job_id'
  ) THEN
    ALTER TABLE public.remote_attempts ADD FOREIGN KEY (job_id) REFERENCES jobs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'job_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'remote_attempts', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.remote_attempts enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'task_instance_id'
  ) THEN
    ALTER TABLE public.remote_attempts ADD FOREIGN KEY (task_instance_id) REFERENCES task_instances(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'task_instance_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'remote_attempts', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.remote_attempts enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'phase'
  ) THEN
    ALTER TABLE public.remote_attempts ADD CHECK (phase IN ('opening', 'active', 'committing', 'unknown', 'committed', 'rolled_back', 'not_executed')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.remote_attempts'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'phase';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'remote_attempts', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.remote_attempts enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
