CREATE TABLE IF NOT EXISTS public.ddl_log (
  id bigserial NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  actor text NOT NULL,
  phase text NOT NULL CHECK (phase IN ('ddl_command_end', 'sql_drop')),
  ddl_tag text NOT NULL,
  object_type text,
  object_identity text,
  command_text text,
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS ddl_log_created_at ON public.ddl_log (created_at);
DO $er$
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.ddl_log'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'phase'
  ) THEN
    ALTER TABLE public.ddl_log ADD CHECK (phase IN ('ddl_command_end', 'sql_drop')) NOT VALID;
  END IF;
END
$er$;
