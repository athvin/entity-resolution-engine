SELECT
  b.id AS binding_id,
  b.org_id,
  b.dataset_id,
  b.source,
  b.read_spec,
  b.cadence,
  b.last_polled_at,
  c.id AS connection_id,
  c.settings
FROM public.dataset_bindings AS b
JOIN public.connections AS c ON c.id = b.connection_id
WHERE b.active AND c.active AND b.direction = 'ingress' AND c.provider = 's3'
ORDER BY b.org_id, b.dataset_id, b.source
