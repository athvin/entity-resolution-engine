UPDATE erweb.orgs_registry
SET provision_state = 'ready', provision_job_id = $job
WHERE org = $org AND founded_by_subject IS NOT NULL
