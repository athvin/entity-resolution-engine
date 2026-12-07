SELECT count(*) AS holders
FROM public.connections
WHERE provider = 's3' AND settings ->> 'external_id' = $external_id
