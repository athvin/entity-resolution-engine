SELECT
  id,
  org_id,
  name,
  display_name,
  provider,
  directions,
  settings,
  salesforce_connection_id,
  secret_ref,
  last_checked_at,
  last_check_ok,
  last_check_detail,
  active,
  created_at,
  updated_at
FROM public.connections
WHERE org_id = $org_id AND active
ORDER BY created_at, id
