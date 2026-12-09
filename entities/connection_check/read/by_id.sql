SELECT
  id,
  org_id,
  connection_id,
  claimed_at,
  finished_at,
  ok,
  detail,
  created_at,
  updated_at
FROM public.connection_checks
WHERE org_id = $org_id AND id = $check_id
