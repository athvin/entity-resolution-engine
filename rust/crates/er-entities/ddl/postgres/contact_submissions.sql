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
