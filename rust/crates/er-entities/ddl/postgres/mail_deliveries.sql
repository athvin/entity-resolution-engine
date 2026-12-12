CREATE TABLE IF NOT EXISTS public.mail_deliveries (
  id text NOT NULL,
  job_id text NOT NULL REFERENCES jobs(id),
  org_id text NOT NULL REFERENCES orgs(id),
  recipient text NOT NULL,
  template text NOT NULL,
  params jsonb NOT NULL,
  state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'sent', 'failed')),
  attempt bigint NOT NULL DEFAULT 0,
  max_attempts bigint NOT NULL DEFAULT 6,
  next_attempt_at timestamptz,
  error text,
  sent_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS mail_deliveries_org_recent ON public.mail_deliveries (org_id, created_at);
CREATE UNIQUE INDEX IF NOT EXISTS mail_deliveries_one_report ON public.mail_deliveries (job_id, recipient, template);
CREATE INDEX IF NOT EXISTS mail_deliveries_claimable ON public.mail_deliveries (state, next_attempt_at);
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.mail_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'job_id'
  ) THEN
    ALTER TABLE public.mail_deliveries ADD FOREIGN KEY (job_id) REFERENCES jobs(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.mail_deliveries'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.mail_deliveries ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
  END IF;
END
$er$;
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.mail_deliveries'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state'
  ) THEN
    ALTER TABLE public.mail_deliveries ADD CHECK (state IN ('pending', 'sent', 'failed')) NOT VALID;
  END IF;
END
$er$;
