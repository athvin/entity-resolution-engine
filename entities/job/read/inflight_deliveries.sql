SELECT dataset_id, params
FROM public.jobs
WHERE org_id = $org_id
  AND kind = 'run_all_incremental'
  AND state IN ('queued', 'running')
ORDER BY id
