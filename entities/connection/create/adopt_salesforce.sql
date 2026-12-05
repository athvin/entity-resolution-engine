INSERT INTO public.connections
  (id, org_id, name, display_name, provider, directions, settings, salesforce_connection_id, secret_ref, active)
SELECT
  s.id, s.org_id, s.name, NULL, 'salesforce', '["ingress", "egress"]'::jsonb, '{}'::jsonb, s.id,
  'salesforce_connections', s.active
FROM public.salesforce_connections AS s
WHERE NOT EXISTS (SELECT 1 FROM public.connections AS c WHERE c.id = s.id)
ON CONFLICT DO NOTHING
