CREATE TABLE IF NOT EXISTS public.tags (
  id text NOT NULL,
  org_id text NOT NULL REFERENCES orgs(id),
  name text NOT NULL,
  description text,
  kind text NOT NULL DEFAULT 'user' CHECK (kind IN ('user', 'system')),
  apply_min_role text CHECK (apply_min_role IN ('steward', 'admin')),
  active boolean NOT NULL DEFAULT true,
  created_by text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (id)
);
CREATE INDEX IF NOT EXISTS tags_org_name ON public.tags (org_id, name);
CREATE UNIQUE INDEX IF NOT EXISTS tags_one_active_per_name ON public.tags (org_id, name) WHERE active;
DO $er$
DECLARE added name;
BEGIN
  IF NOT EXISTS (
    SELECT 1 FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id'
  ) THEN
    ALTER TABLE public.tags ADD FOREIGN KEY (org_id) REFERENCES orgs(id) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'f'
      AND cardinality(c.conkey) = 1 AND a.attname = 'org_id';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'tags', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.tags enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind'
  ) THEN
    ALTER TABLE public.tags ADD CHECK (kind IN ('user', 'system')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'kind';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'tags', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.tags enforces new writes only: existing rows violate it', added;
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
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'apply_min_role'
  ) THEN
    ALTER TABLE public.tags ADD CHECK (apply_min_role IN ('steward', 'admin')) NOT VALID;
    SELECT c.conname INTO added FROM pg_constraint c
    JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
    WHERE c.conrelid = 'public.tags'::regclass AND c.contype = 'c'
      AND cardinality(c.conkey) = 1 AND a.attname = 'apply_min_role';
    BEGIN
      EXECUTE format('ALTER TABLE public.%I VALIDATE CONSTRAINT %I', 'tags', added);
    EXCEPTION WHEN check_violation OR foreign_key_violation THEN
      RAISE WARNING 'constraint % on public.tags enforces new writes only: existing rows violate it', added;
    END;
  END IF;
END
$er$;
CREATE TABLE IF NOT EXISTS public.tags_history (
  history_id bigserial NOT NULL,
  row_id text NOT NULL,
  op text NOT NULL CHECK (op IN ('insert', 'update', 'delete')),
  changed_at timestamptz NOT NULL DEFAULT now(),
  actor text NOT NULL,
  old_row jsonb,
  new_row jsonb,
  PRIMARY KEY (history_id)
);
CREATE INDEX IF NOT EXISTS tags_history_row_id ON public.tags_history (row_id);
CREATE INDEX IF NOT EXISTS tags_history_changed_at ON public.tags_history (changed_at);
CREATE OR REPLACE TRIGGER er_history_tags
  AFTER INSERT OR UPDATE OR DELETE ON public.tags
  FOR EACH ROW EXECUTE FUNCTION public.er_history('tags_history');
