SELECT
  j.id,
  j.kind,
  j.finished_at,
  CAST(t.output -> 'doc' ->> 'snapshot' AS BIGINT) AS snapshot
FROM public.jobs AS j
JOIN public.task_instances AS t ON t.job_id = j.id AND t.task_id = 'finish' AND t.live
WHERE j.dataset_id = $dataset_id
  AND j.state = 'succeeded'
  AND j.kind IN ('run_all_full', 'run_all_incremental', 'correct', 'apply_corrections')
  AND ($run_id::text IS NULL OR j.id = $run_id)
ORDER BY j.finished_at DESC, j.id DESC
LIMIT 1
