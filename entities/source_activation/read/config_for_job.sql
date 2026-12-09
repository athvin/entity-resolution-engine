SELECT cv.yaml
FROM public.source_activations a
JOIN public.config_versions cv ON cv.id = a.config_version_id
  AND cv.org_id = a.org_id AND cv.dataset_id = a.dataset_id
WHERE a.org_id = $org_id AND a.dataset_id = $dataset_id
  AND (a.train_job_id = $job_id OR a.rebuild_job_id = $job_id OR a.sample_job_id = $job_id)
