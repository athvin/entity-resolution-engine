CREATE TABLE IF NOT EXISTS public.run_costs (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  dataset_id text REFERENCES datasets(id),
  job_id text NOT NULL,
  task_instance_id text NOT NULL,
  task_id text NOT NULL,
  resource_class text,
  node_name text NOT NULL,
  attempt_state text NOT NULL,
  billing_period text NOT NULL,
  wait_seconds double precision NOT NULL,
  run_seconds double precision NOT NULL,
  allocated_usd double precision NOT NULL,
  billed_usd double precision,
  billed_as_of timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id),
  UNIQUE (task_instance_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS run_costs_attempt ON public.run_costs (task_instance_id);
CREATE INDEX IF NOT EXISTS run_costs_org_period ON public.run_costs (org_id, billing_period, dataset_id);
CREATE INDEX IF NOT EXISTS run_costs_dataset_period ON public.run_costs (dataset_id, billing_period);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.run_costs'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.run_costs ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.run_costs'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'run_costs', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.run_costs enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.run_costs'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id'
  ) THEN
    ALTER TABLE public.run_costs ADD FOREIGN KEY (dataset_id) REFERENCES datasets(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.run_costs'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'dataset_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'run_costs', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.run_costs enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
