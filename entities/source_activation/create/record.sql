INSERT INTO public.source_activations
  (id, org_id, dataset_id, source, base_version, config_version_id, request_key_hash,
   request_hash, delivery_id, train_job_id, rebuild_job_id, sample_job_id, created_by)
VALUES
  ($id, $org_id, $dataset_id, $source, $base_version, $config_version_id, $request_key_hash,
   $request_hash, $delivery_id, $train_job_id, $rebuild_job_id, $sample_job_id, $created_by)
