SELECT
  id,
  org_id,
  dataset_id,
  connection_id,
  direction,
  source,
  read_spec,
  cadence,
  schedule_id,
  result_kinds,
  format,
  delivery_trigger,
  path_template,
  last_polled_at,
  active,
  created_at,
  updated_at
FROM public.dataset_bindings
WHERE org_id = $org_id AND connection_id = $connection_id AND active
ORDER BY created_at, id
