UPDATE public.connection_checks
SET claimed_at = now(), updated_at = now()
WHERE id = (
  SELECT c.id FROM public.connection_checks c
  WHERE c.claimed_at IS NULL
    AND c.created_at > now() - make_interval(secs => ($fresh_secs::bigint)::double precision)
  ORDER BY c.created_at
  FOR UPDATE OF c SKIP LOCKED
  LIMIT 1)
RETURNING
  id,
  org_id,
  connection_id,
  claimed_at,
  finished_at,
  ok,
  detail,
  created_at,
  updated_at
