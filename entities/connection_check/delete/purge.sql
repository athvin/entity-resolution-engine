DELETE FROM public.connection_checks
WHERE id IN (
  SELECT id FROM public.connection_checks
  WHERE created_at < now() - make_interval(days => 1)
  LIMIT $batch
)
