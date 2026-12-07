SELECT
  id,
  org_id,
  dataset_id,
  url,
  events,
  secret,
  active,
  created_at,
  updated_at
FROM public.webhooks
WHERE org_id = $org_id AND active
  AND (events @> to_jsonb($event_type::text) OR jsonb_array_length(events) = 0)
  -- A subscription scoped to a dataset hears only that dataset's events; an
  -- org-wide one (NULL) hears every dataset's. An event with no dataset (an
  -- org-level job) compares NULL, which is never true, so it reaches org-wide
  -- subscribers only.
  AND (dataset_id IS NULL OR dataset_id = $dataset_id)
ORDER BY created_at
