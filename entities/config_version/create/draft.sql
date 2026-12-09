INSERT INTO public.config_versions (id, org_id, dataset_id, version, yaml, config_hash, created_by, source_draft_fingerprint)
SELECT $id, $org_id, $dataset_id, coalesce(max(version), 0) + 1, $yaml, $config_hash, $created_by, $source_draft_fingerprint
FROM public.config_versions WHERE dataset_id = $dataset_id
ON CONFLICT (dataset_id, version) DO NOTHING
RETURNING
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
