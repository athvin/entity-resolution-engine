CREATE TABLE IF NOT EXISTS public.contact_submissions (
  id text NOT NULL,
  topic text NOT NULL CHECK (topic IN ('general', 'support')),
  name text NOT NULL,
  reply_email text NOT NULL,
  message text NOT NULL,
  state text NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'sending', 'submitted', 'delivered', 'failed', 'uncertain', 'resolved')),
  attempt bigint NOT NULL DEFAULT 0,
  retry_count bigint NOT NULL DEFAULT 0,
  due_at timestamptz,
  failure text,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS contact_submissions_due ON public.contact_submissions (state, due_at);
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.contact_submissions'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'topic'
  ) THEN
    ALTER TABLE public.contact_submissions ADD CHECK (topic IN ('general', 'support')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.contact_submissions'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'topic';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'contact_submissions', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.contact_submissions enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.contact_submissions'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state'
  ) THEN
    ALTER TABLE public.contact_submissions ADD CHECK (state IN ('pending', 'sending', 'submitted', 'delivered', 'failed', 'uncertain', 'resolved')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.contact_submissions'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'state';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'contact_submissions', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.contact_submissions enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
