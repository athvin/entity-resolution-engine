SELECT a.id, a.source, cv.version AS config_version, a.delivery_id,
       a.train_job_id, training.state AS train_state,
       a.rebuild_job_id, rebuild.state AS rebuild_state,
       a.sample_job_id, sample_job.state AS sample_state, sample_job.run_id AS run_id
FROM public.source_activations a
JOIN public.config_versions cv ON cv.org_id = a.org_id
 AND cv.dataset_id = a.dataset_id AND cv.id = a.config_version_id
JOIN public.jobs sample_job ON sample_job.org_id = a.org_id
 AND sample_job.dataset_id = a.dataset_id AND sample_job.id = a.sample_job_id
LEFT JOIN public.jobs training ON training.org_id = a.org_id
 AND training.dataset_id = a.dataset_id AND training.id = a.train_job_id
LEFT JOIN public.jobs rebuild ON rebuild.org_id = a.org_id
 AND rebuild.dataset_id = a.dataset_id AND rebuild.id = a.rebuild_job_id
WHERE a.org_id = $org_id AND a.dataset_id = $dataset_id AND a.id = $id
