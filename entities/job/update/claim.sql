UPDATE public.jobs
SET state = 'dispatching', started_at = now(), updated_at = now(),
    -- Count the attempt as it is handed out: a worker that dies without
    -- reporting has still used one, which is what stops an infinite retry.
    attempt = jobs.attempt + 1
WHERE id = (
  SELECT j.id FROM public.jobs j
  WHERE j.state = 'queued' AND (j.not_before IS NULL OR j.not_before <= now())
    -- Delayed retries keep their place in a publication. A later publication
    -- can proceed after failure. Required failures are settled by the dispatcher.
    AND NOT EXISTS (
      SELECT 1 FROM public.config_job_orders ordered
      JOIN public.jobs predecessor ON predecessor.id = ordered.predecessor_job_id
        AND predecessor.dataset_id = ordered.dataset_id AND predecessor.org_id = ordered.org_id
      WHERE ordered.job_id = j.id AND ordered.org_id = j.org_id AND predecessor.state NOT IN ('succeeded', 'failed', 'canceled'))
    -- Dispatch the old release's already-queued publications before the first
    -- ordered publication. These jobs have no row in the new ordering table.
    AND NOT EXISTS (
      SELECT 1 FROM public.config_job_orders ordered
      JOIN public.jobs legacy ON legacy.dataset_id = ordered.dataset_id AND legacy.org_id = ordered.org_id
      WHERE ordered.job_id = j.id AND ordered.org_id = j.org_id AND ordered.predecessor_job_id IS NULL
        AND legacy.id <> j.id AND legacy.kind IN ('train', 'run_all_full')
        AND starts_with(legacy.idempotency_key, 'publish:' || ordered.dataset_id || ':')
        AND legacy.state NOT IN ('succeeded', 'failed', 'canceled')
        AND NOT EXISTS (SELECT 1 FROM public.config_job_orders known WHERE known.job_id = legacy.id))
    -- The writer lock, per DATASET (each dataset is its own lake). An
    -- org-level job (dataset_id IS NULL: provision, a pre-dataset row)
    -- conflicts with ANY active job of its org — it reconciles the org's
    -- lakes, so nothing of the org's may run beside it, and vice versa.
    AND NOT EXISTS (
      SELECT 1 FROM public.jobs a
      WHERE a.state IN ('dispatching', 'running', 'canceling')
        AND ((j.dataset_id IS NOT NULL
                AND (a.dataset_id = j.dataset_id
                       OR (a.org_id = j.org_id AND a.dataset_id IS NULL)))
          OR (j.dataset_id IS NULL AND a.org_id = j.org_id)))
    -- The remote-execution fence: a dataset whose last remote attempt has no
    -- established publication outcome admits no writer of ANY backend until
    -- reconciliation releases it, so neither a retry nor an embedded run can
    -- race a commit that may still land. An org-level job waits on all of them.
    AND NOT EXISTS (
      SELECT 1 FROM public.remote_attempts r
      WHERE r.released_at IS NULL
        AND ((j.dataset_id IS NOT NULL AND r.dataset_id = j.dataset_id)
          OR (j.dataset_id IS NULL AND r.org_id = j.org_id)))
    -- The noisy-neighbor cap: at most N active jobs per org across its
    -- datasets. A COUNT cannot be index-enforced, so the claim transaction
    -- holds an advisory lock (pg.rs) and the per-dataset partial unique above
    -- stays the database-level backstop.
    AND (SELECT count(*) FROM public.jobs c
         WHERE c.org_id = j.org_id
           AND c.state IN ('dispatching', 'running', 'canceling'))
        < coalesce((SELECT o.max_concurrent_jobs FROM public.orgs o
                    WHERE o.id = j.org_id), $default_cap)
  ORDER BY j.priority DESC, j.id
  FOR UPDATE SKIP LOCKED
  LIMIT 1)
RETURNING
  id,
  org_id,
  dataset_id,
  kind,
  params,
  state,
  priority,
  idempotency_key,
  run_id,
  attempt,
  max_attempts,
  error_class,
  error_detail,
  not_before,
  created_by,
  schedule_id,
  resource_class,
  trace_context,
  structural_fingerprint,
  policy_hash,
  image_digest,
  clear_number,
  owner_epoch,
  created_at,
  updated_at,
  started_at,
  finished_at
