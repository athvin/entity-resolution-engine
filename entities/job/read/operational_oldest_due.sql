-- When the oldest job the dispatcher could claim right now became due: a
-- delayed job (a purge's grace, a retry's backoff) is not due yet, and a
-- resumed or reopened job is due from its resume, not its first enqueue.
SELECT min(COALESCE(j.not_before, j.created_at)) AS oldest_due_at
FROM public.jobs j
WHERE j.state = 'queued' AND (j.not_before IS NULL OR j.not_before <= now())
  -- The two holds claim.sql applies by design, copied from it. A job behind
  -- its dataset's writer lock or its org's concurrency cap is waiting its
  -- turn, not stuck, and nobody has to act on it.
  AND NOT EXISTS (
    SELECT 1 FROM public.jobs a
    WHERE a.state IN ('dispatching', 'running', 'canceling')
      AND ((j.dataset_id IS NOT NULL
              AND (a.dataset_id = j.dataset_id
                     OR (a.org_id = j.org_id AND a.dataset_id IS NULL)))
        OR (j.dataset_id IS NULL AND a.org_id = j.org_id)))
  AND (SELECT count(*) FROM public.jobs c
       WHERE c.org_id = j.org_id
         AND c.state IN ('dispatching', 'running', 'canceling'))
      < coalesce((SELECT o.max_concurrent_jobs FROM public.orgs o
                  WHERE o.id = j.org_id), $default_cap)
  -- claim.sql's third hold, an unreleased remote attempt, is deliberately NOT
  -- copied. That fence lasts until reconciliation establishes the attempt's
  -- outcome; one that outlives its job by fifteen minutes is reconciliation
  -- stuck and the dataset wedged, which is someone's to act on.
