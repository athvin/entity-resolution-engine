SELECT
  id,
  org_id,
  dataset_id,
  version,
  yaml,
  config_hash,
  state,
  tier,
  created_by,
  source_draft_fingerprint,
  created_at,
  published_at,
  updated_at
FROM public.config_versions
WHERE dataset_id = $dataset_id AND source_draft_fingerprint = $fingerprint
