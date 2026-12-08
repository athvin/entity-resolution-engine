SELECT id, org_id, dataset_id, source, base_version, config_version_id, request_key_hash,
       request_hash, delivery_id, train_job_id, rebuild_job_id, sample_job_id, created_by,
       projection_retry_at, projected_at, created_at, updated_at
FROM public.source_activations
WHERE org_id = $org_id AND dataset_id = $dataset_id AND created_by = $created_by AND request_key_hash = $request_key_hash
